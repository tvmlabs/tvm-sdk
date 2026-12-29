use std::cell::RefCell;
use std::cmp::max;
use std::io::Cursor;
use std::io::Read;
use std::io::Write;
use std::sync::Arc;

use fastbloom::BloomFilter;
use smallvec::SmallVec;
use smallvec::smallvec;

use crate::ByteOrderRead;
use crate::Cell;
use crate::CellType;
use crate::DEPTH_SIZE;
use crate::ExceptionCode;
use crate::HashableCell;
use crate::LevelMask;
use crate::MAX_DATA_BITS;
use crate::MAX_DEPTH;
use crate::MAX_LEVEL;
use crate::MAX_REFERENCES_COUNT;
use crate::SHA256_SIZE;
use crate::Sha256;
use crate::UInt256;
use crate::cell;
use crate::cell::EXTERNAL_CELL_MAX_SIZE;
use crate::cell::EXTERNAL_CELL_MIN_SIZE;
use crate::cell::cell_data::CellData;
use crate::error;
use crate::fail;

#[derive(Clone, Debug)]
pub struct DataCell {
    cell_data: CellData,
    references: SmallVec<[Cell; 4]>, /* TODO make array - you already know cells refs count, or
                                      * may be vector */
    tree_bits_count: u64,
    tree_cell_count: u64,
}

impl Default for DataCell {
    fn default() -> Self {
        Self::new()
    }
}

use thiserror::Error;
#[derive(Debug, Error, PartialEq)]
pub enum DataCellError {
    #[error("reached max BOC tree size allowed by current Node State limitations")]
    MaxBOCSizeExceeded,
}

thread_local! {
    static UNIQUE_BLOOM: RefCell<BloomFilter> =
        RefCell::new(BloomFilter::with_false_pos(0.00001).seed(&0u128).expected_items(1000000));
}

impl DataCell {
    thread_local! {
        pub static UNIQUE_MAX_ALLOWED_CELL_DEPTH: RefCell<Option<u16>> = const { RefCell::new(None) };
        pub static UNIQUE_MAX_ALLOWED_NESTED_CELL_BIT_COUNT: RefCell<Option<u64>> = const { RefCell::new(None) };
    }

    pub fn reset_unique_bloom() {
        UNIQUE_BLOOM.with_borrow_mut(|bloom| bloom.clear());
    }

    pub fn new() -> Self {
        Self::with_refs_and_data(smallvec![], &[0x80]).unwrap()
    }

    pub fn with_refs_and_data(
        references: SmallVec<[Cell; 4]>,
        data: &[u8], // with completion tag (for big cell - without)!
    ) -> crate::Result<DataCell> {
        Self::with_params(references, data, CellType::Ordinary, 0, None, None, None, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_params(
        references: SmallVec<[Cell; 4]>,
        data: &[u8], // with completion tag (for big cell - without)!
        cell_type: CellType,
        level_mask: u8,
        max_depth: Option<u16>,
        hashes: Option<[UInt256; 4]>,
        depths: Option<[u16; 4]>,
        extern_tree_bits_count: Option<u64>,
        extern_tree_cell_count: Option<u64>,
    ) -> crate::Result<DataCell> {
        assert_eq!(hashes.is_some(), depths.is_some());
        let store_hashes = hashes.is_some();
        let cell_data = CellData::with_params(
            cell_type,
            data,
            level_mask,
            references.len() as u8,
            store_hashes,
            hashes,
            depths,
        )?;
        Self::construct_cell(
            cell_data,
            references,
            max_depth,
            true,
            extern_tree_bits_count,
            extern_tree_cell_count,
        )
    }

    pub fn with_external_data(
        references: SmallVec<[Cell; 4]>,
        buffer: &Arc<Vec<u8>>,
        offset: usize,
        max_depth: Option<u16>,
        force_finalization: bool,
    ) -> crate::Result<DataCell> {
        let cell_data = CellData::with_external_data(buffer, offset)?;
        Self::construct_cell(cell_data, references, max_depth, force_finalization, None, None)
    }

    pub fn with_raw_data(
        references: SmallVec<[Cell; 4]>,
        data: Vec<u8>,
        max_depth: Option<u16>,
        force_finalization: bool,
    ) -> crate::Result<DataCell> {
        let cell_data = CellData::with_raw_data(data)?;
        Self::construct_cell(cell_data, references, max_depth, force_finalization, None, None)
    }

    fn construct_cell(
        cell_data: CellData,
        references: SmallVec<[Cell; 4]>,
        max_depth: Option<u16>,
        force_finalization: bool,
        extern_tree_bits_count: Option<u64>,
        extern_tree_cell_count: Option<u64>,
    ) -> crate::Result<DataCell> {
        const MAX_56_BITS: u64 = 0x00FF_FFFF_FFFF_FFFFu64;
        let mut tree_bits_count = cell_data.bit_length() as u64;
        let mut tree_cell_count = 1u64;

        // let mut unique_cells = UNIQUE_CELLS.get();
        let mut depths = Vec::new();
        let mut depth = 0u16;
        let mut depth2 = 0u64;
        let mut refs = 0usize;
        let mut count = 0u64;
        let mut counts = Vec::new();
        for r in references.iter() {
            if UNIQUE_BLOOM.with_borrow(|x| x.contains(&HashableCell::Any(r.clone()))) {
                // Do not count cells we've already seen.
            } else {
                UNIQUE_BLOOM.with_borrow_mut(|x| x.insert(&HashableCell::Any(r.clone())));
                // Count new cell exactly once
                depths.push(r.depths());
                depth = depth.max(r.depths().into_iter().fold(0u16, u16::saturating_add));
                depth2 = depth2.saturating_add(r.tree_cell_count());
                counts.push(r.tree_bits_count());
                count = count.saturating_add(r.tree_bits_count());
                refs = refs.saturating_add(r.references_count());
            }
        }
        if Self::UNIQUE_MAX_ALLOWED_CELL_DEPTH.with_borrow(|x| match x {
            None => false,
            Some(x) => depth >= *x,
        }) || Self::UNIQUE_MAX_ALLOWED_NESTED_CELL_BIT_COUNT.with_borrow(|x| match x {
            None => false,
            Some(x) => count >= *x,
        }) {
            log::debug!("Depths {:?}, counts {:?}", depths, counts);
            log::debug!("Depth {:?}, count {:?}", depth, count);
            log::debug!("Depth2 {:?}, refs {:?}", depth2, refs);
            fail!(DataCellError::MaxBOCSizeExceeded)
        }
        if let Some(b) = extern_tree_bits_count {
            tree_bits_count = tree_bits_count.saturating_add(b)
        }
        if let Some(c) = extern_tree_cell_count {
            tree_cell_count = tree_cell_count.saturating_add(c)
        }
        if tree_bits_count > MAX_56_BITS {
            tree_bits_count = MAX_56_BITS;
        }
        if tree_cell_count > MAX_56_BITS {
            tree_cell_count = MAX_56_BITS;
        }
        let mut cell = DataCell { cell_data, references, tree_bits_count, tree_cell_count };
        cell.finalize(force_finalization, max_depth)?;
        Ok(cell)
    }

    // BOC3 validation must not update the thread-local construction counters.
    pub(super) fn validate_boc3(
        buffer: &Arc<Vec<u8>>,
        offset: usize,
        references: SmallVec<[Cell; 4]>,
        max_depth: u16,
    ) -> crate::Result<(u64, u64)> {
        let raw = &buffer[offset..];
        let kind = cell::cell_type(raw);
        let cell_data = if kind == CellType::PrunedBranch {
            // BOC3 adds a representation hash even for pruned branches.
            let mut bytes = vec![raw[0] & !cell::HASHES_D1_FLAG, raw[1]];
            bytes.extend_from_slice(cell::cell_data(raw));
            CellData::with_raw_data(bytes)?
        } else {
            CellData::with_external_data(buffer, offset)?
        };
        // Match construct_cell without external overrides. External cells
        // supply their own counters in the payload during finalization.
        let tree_bits_count = cell_data.bit_length() as u64;
        let mut cell = Self { cell_data, references, tree_bits_count, tree_cell_count: 1 };
        cell.finalize(true, Some(max_depth))?;
        if matches!(kind, CellType::PrunedBranch | CellType::External)
            && (cell.hash(3).as_slice() != cell::hash(raw, 0)
                || cell.depth(3) != cell::depth(raw, 0))
        {
            fail!("Invalid BOC3 representation hash or depth");
        }
        Ok((cell.tree_cell_count, cell.tree_bits_count))
    }

    fn finalize(&mut self, force: bool, max_depth: Option<u16>) -> crate::Result<()> {
        if !force && self.store_hashes() {
            return Ok(());
        }

        // let now = std::time::Instant::now();

        // Check data size and references count

        let max_depth = max_depth.unwrap_or(MAX_DEPTH).min(MAX_DEPTH);
        let bit_len = self.bit_length();
        let cell_type = self.cell_type();
        let store_hashes = self.store_hashes();

        // println!("{} {}bits {:03b}", self.cell_type(), bit_len,
        // self.level_mask().mask());

        match cell_type {
            CellType::PrunedBranch => {
                // type + level_mask + level * (hashes + depths)
                let expected =
                    8 * (1 + 1 + (self.level_mask().level() as usize) * (SHA256_SIZE + DEPTH_SIZE));
                if bit_len != expected {
                    fail!("fail creating pruned branch cell: {} != {}", bit_len, expected)
                }
                if !self.references.is_empty() {
                    fail!(
                        "fail creating pruned branch cell: references {} != 0",
                        self.references.len()
                    )
                }
                if self.data()[0] != u8::from(CellType::PrunedBranch) {
                    fail!(
                        "fail creating pruned branch cell: data[0] {} != {}",
                        self.data()[0],
                        u8::from(CellType::PrunedBranch)
                    )
                }
                if self.data()[1] != self.cell_data.level_mask().0 {
                    fail!(
                        "fail creating pruned branch cell: data[1] {} != {}",
                        self.data()[1],
                        self.cell_data.level_mask().0
                    )
                }
                let level = self.level_mask().level() as usize;
                if level == 0 {
                    fail!("Pruned branch cell must have non zero level");
                }
                let data = self.data();
                let mut offset = 1 + 1 + level * SHA256_SIZE;
                for _ in 0..level {
                    let depth = ((data[offset] as u16) << 8) | (data[offset + 1] as u16);
                    if depth > max_depth {
                        fail!("Depth of pruned branch cell is too big");
                    }
                    offset += DEPTH_SIZE;
                }
                if store_hashes {
                    fail!("store_hashes flag is not supported for pruned branch cell");
                }
            }
            CellType::MerkleProof => {
                // type + hash + depth
                if bit_len != 8 * (1 + SHA256_SIZE + 2) {
                    fail!(
                        "fail creating merkle proof cell: bit_len {} != {}",
                        bit_len,
                        8 * (1 + SHA256_SIZE + 2)
                    )
                }
                if self.references.len() != 1 {
                    fail!(
                        "fail creating merkle proof cell: references {} != 1",
                        self.references.len()
                    )
                }
            }
            CellType::MerkleUpdate => {
                // type + 2 * (hash + depth)
                if bit_len != 8 * (1 + 2 * (SHA256_SIZE + 2)) {
                    fail!(
                        "fail creating merkle update cell: bit_len {} != {}",
                        bit_len,
                        8 * (1 + 2 * (SHA256_SIZE + 2))
                    )
                }
                if self.references.len() != 2 {
                    fail!(
                        "fail creating merkle update cell: references {} != 2",
                        self.references.len()
                    )
                }
            }
            CellType::Ordinary => {
                if bit_len > MAX_DATA_BITS {
                    fail!("fail creating ordinary cell: bit_len {} > {}", bit_len, MAX_DATA_BITS)
                }
                if self.references.len() > MAX_REFERENCES_COUNT {
                    fail!(
                        "fail creating ordinary cell: references {} > {}",
                        self.references.len(),
                        MAX_REFERENCES_COUNT
                    )
                }
            }
            CellType::LibraryReference => {
                if bit_len != 8 * (1 + SHA256_SIZE) {
                    fail!(
                        "fail creating libray reference cell: bit_len {} != {}",
                        bit_len,
                        8 * (1 + SHA256_SIZE)
                    )
                }
                if !self.references.is_empty() {
                    fail!(
                        "fail creating libray reference cell: references {} != 0",
                        self.references.len()
                    )
                }
            }
            CellType::Big => {
                if !cell::is_big_cell(self.raw_data()?) {
                    fail!("Invalid big cell descriptor");
                }
            }
            CellType::External => {
                // type + hash + depth + (tree cells count len | tree bits count
                // len) + tree cells count + tree bits count
                let min_required_len = 8 * (EXTERNAL_CELL_MIN_SIZE);
                if bit_len < min_required_len {
                    fail!("fail creating external cell: bit_len {} < {}", bit_len, min_required_len)
                }
                if !self.references.is_empty() {
                    fail!("fail creating external cell: references {} != 0", self.references.len())
                }
                if self.depth(0) > max_depth {
                    fail!("Depth of external cell is too big");
                }
                let lengths_offset = 1 + SHA256_SIZE + 2;
                let mut reader = Cursor::new(&self.data()[lengths_offset..]);
                let lengths = reader.read_byte()?;
                let tree_cells_count_len = (lengths >> 4) as usize;
                let tree_bits_count_len = (lengths & 0x0F) as usize;

                if tree_cells_count_len > 8 || tree_bits_count_len > 8 {
                    fail!("Invalid external cell counter length");
                }
                if bit_len != 8 * (lengths_offset + 1 + tree_bits_count_len + tree_cells_count_len)
                {
                    fail!(
                        "fail creating external cell: bit_len {} != {}",
                        bit_len,
                        8 * (lengths_offset + 1 + tree_bits_count_len + tree_cells_count_len)
                    )
                }

                let mut buffer = [0u8; 8];
                reader.read_exact(&mut buffer[8 - tree_cells_count_len..])?;
                let tree_cell_count = u64::from_be_bytes(buffer);
                let mut buffer = [0u8; 8];
                reader.read_exact(&mut buffer[8 - tree_bits_count_len..])?;
                let tree_bits_count = u64::from_be_bytes(buffer);

                self.tree_bits_count = tree_bits_count;
                self.tree_cell_count = tree_cell_count;

                // hashes are not calculated for external cell
                return Ok(());
            }
            CellType::Unknown => {
                fail!("fail creating unknown cell")
            }
        }

        // Check level

        let mut children_mask = LevelMask::with_mask(0);
        for child in self.references.iter() {
            children_mask |= child.level_mask();
        }
        let level_mask = match cell_type {
            CellType::Ordinary => children_mask,
            CellType::PrunedBranch => self.level_mask(),
            CellType::LibraryReference => LevelMask::with_mask(0),
            CellType::MerkleProof => LevelMask::for_merkle_cell(children_mask),
            CellType::MerkleUpdate => LevelMask::for_merkle_cell(children_mask),
            CellType::Big => LevelMask::with_mask(0),
            CellType::External => LevelMask::with_mask(0),
            CellType::Unknown => fail!(ExceptionCode::RangeCheckError),
        };
        if self.cell_data.level_mask() != level_mask {
            fail!(
                "Level mask mismatch {} != {}, type: {}",
                self.cell_data.level_mask(),
                level_mask,
                cell_type
            );
        }

        // calculate hashes and depths

        let is_merkle_cell = cell_type.is_merkle();
        let is_pruned_cell = cell_type.is_pruned();

        let mut d1d2: [u8; 2] = self.raw_data()?[..2].try_into()?;

        // Hashes are calculated started from the smallest indexes.
        // Representation hash is calculated last and "includes" all previous
        // hashes For pruned branch cell only representation hash is
        // calculated
        let mut hash_array_index = 0;
        for i in 0..=3 {
            // Hash is calculated only for "1" bits of level mask.
            // Hash for i = 0 is calculated anyway.
            // For example if mask = 0b010 i = 0, 2
            // for example if mask = 0b001 i = 0, 1
            // for example if mask = 0b011 i = 0, 1, 2
            if i != 0 && (is_pruned_cell || ((1 << (i - 1)) & level_mask.mask()) == 0) {
                continue;
            }

            let mut hasher = Sha256::new();
            let mut depth = 0;

            if cell_type == CellType::Big {
                // For big cell representation hash is calculated only from data
                hasher.update(self.data());
            } else {
                // descr bytes
                let level_mask =
                    if is_pruned_cell { self.level_mask() } else { LevelMask::with_level(i as u8) };
                d1d2[0] = cell::calc_d1(level_mask, false, cell_type, self.references.len());
                hasher.update(d1d2);

                // data
                if i == 0 {
                    let data_size = (bit_len / 8) + usize::from(bit_len % 8 != 0);
                    hasher.update(&self.data()[..data_size]);
                } else {
                    hasher.update(self.cell_data.raw_hash(i - 1));
                }

                // depth
                for child in self.references.iter() {
                    let child_depth = child.depth(i + is_merkle_cell as usize);
                    depth = max(depth, child_depth.saturating_add(1));
                    if depth > max_depth {
                        fail!("fail creating cell: depth {} > {}", depth, max_depth)
                    }
                    hasher.update(child_depth.to_be_bytes());
                }

                // hashes
                for child in self.references.iter() {
                    let child_hash = child.hash(i + is_merkle_cell as usize);
                    hasher.update(child_hash.as_slice());
                }
            }

            let hash = hasher.finalize();
            if store_hashes {
                let stored_depth = self.cell_data.depth(i);
                if depth != stored_depth {
                    fail!(
                        "Calculated depth is not equal stored one ({} != {})",
                        depth,
                        stored_depth
                    );
                }
                let stored_hash = self.cell_data.raw_hash(i);
                if hash.as_slice() != stored_hash {
                    fail!("Calculated hash is not equal stored one");
                }
            } else {
                self.cell_data.set_hash_depth(hash_array_index, hash.as_slice(), depth)?;
                hash_array_index += 1;
            }
        }

        // FINALIZATION_NANOS.fetch_add(now.elapsed().as_nanos() as u64,
        // Ordering::Relaxed);

        Ok(())
    }

    pub fn cell_data(&self) -> &CellData {
        &self.cell_data
    }

    pub(crate) fn data(&self) -> &[u8] {
        self.cell_data.data()
    }

    pub(crate) fn raw_data(&self) -> crate::Result<&[u8]> {
        Ok(self.cell_data.raw_data())
    }

    pub(crate) fn bit_length(&self) -> usize {
        self.cell_data.bit_length()
    }

    pub(crate) fn references_count(&self) -> usize {
        self.references.len()
    }

    pub(crate) fn reference(&self, index: usize) -> crate::Result<Cell> {
        self.references.get(index).cloned().ok_or_else(|| error!(ExceptionCode::CellUnderflow))
    }

    pub(crate) fn cell_type(&self) -> CellType {
        self.cell_data.cell_type()
    }

    pub(crate) fn level_mask(&self) -> LevelMask {
        self.cell_data.level_mask()
    }

    pub(crate) fn hash(&self, index: usize) -> UInt256 {
        self.cell_data().hash(index)
    }

    pub(crate) fn depth(&self, index: usize) -> u16 {
        self.cell_data().depth(index)
    }

    pub(crate) fn store_hashes(&self) -> bool {
        self.cell_data().store_hashes()
    }

    pub(crate) fn tree_bits_count(&self) -> u64 {
        self.tree_bits_count
    }

    pub(crate) fn tree_cell_count(&self) -> u64 {
        self.tree_cell_count
    }

    pub(crate) fn to_external(&self) -> crate::Result<Cell> {
        if self.cell_type() != CellType::Ordinary && self.cell_type() != CellType::Big {
            fail!("Only ordinary and big cells can be converted to external")
        }

        let mut data = [0u8; EXTERNAL_CELL_MAX_SIZE + 1]; // including tag byte
        let mut cursor = Cursor::new(data.as_mut());
        cursor.write_all(&[CellType::EXTERNAL])?;
        cursor.write_all(self.hash(MAX_LEVEL).as_slice())?;
        cursor.write_all(&self.depth(MAX_LEVEL).to_be_bytes())?;

        let tree_cells_count = self.tree_cell_count.to_be_bytes();
        let tree_cells_count_len = 8 - self.tree_cell_count.leading_zeros() as u8 / 8;
        let tree_bits_count = self.tree_bits_count.to_be_bytes();
        let tree_bits_count_len = 8 - self.tree_bits_count.leading_zeros() as u8 / 8;
        cursor.write_all(&[(tree_cells_count_len << 4) | tree_bits_count_len])?;
        cursor.write_all(&tree_cells_count[8 - tree_cells_count_len as usize..])?;
        cursor.write_all(&tree_bits_count[8 - tree_bits_count_len as usize..])?;
        cursor.write_all(&[0x80])?;
        let size = cursor.position() as usize;

        let cell = DataCell::with_params(
            smallvec![],
            &cursor.into_inner()[..size],
            CellType::External,
            0,
            None,
            None,
            None,
            None,
            None,
        )?;

        Ok(Cell::with_data(cell))
    }
}
