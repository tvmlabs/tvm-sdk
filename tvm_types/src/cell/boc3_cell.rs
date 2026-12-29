use std::io::Seek;
use std::io::Write;
use std::sync::Arc;

use crate::Cell;
use crate::CellType;
use crate::DEPTH_SIZE;
use crate::LevelMask;
use crate::SHA256_SIZE;
use crate::UInt256;
use crate::boc::BOC_V3_TAG;
use crate::cell;
use crate::fail;

type Offset = u32;
const OFFSET_SIZE: usize = 4;

pub fn write_boc3_to_bytes(root_cells: &[Cell]) -> crate::Result<Vec<u8>> {
    let mut result = Vec::new();
    write_boc3(&mut std::io::Cursor::new(&mut result), root_cells)?;
    Ok(result)
}

trait WriteInts {
    fn write_u32_be(&mut self, value: u32) -> std::io::Result<()>;
    fn write_u8(&mut self, value: u8) -> std::io::Result<()>;
}

impl<W: Write> WriteInts for W {
    fn write_u32_be(&mut self, value: u32) -> std::io::Result<()> {
        self.write_all(&value.to_be_bytes())
    }

    fn write_u8(&mut self, value: u8) -> std::io::Result<()> {
        self.write_all(&[value])
    }
}

pub fn write_boc3<W: Write + Seek>(writer: &mut W, root_cells: &[Cell]) -> crate::Result<()> {
    writer.write_u32_be(BOC_V3_TAG)?;
    writer.write_u32_be(root_cells.len() as u32)?;

    let root_offsets_start = writer.stream_position()?;
    for _ in 0..root_cells.len() {
        writer.write_u32_be(0)?;
    }
    let mut offset = 4 + 4 + (OFFSET_SIZE * root_cells.len()) as u32;

    let mut root_offsets = Vec::with_capacity(root_cells.len());
    for cell in root_cells {
        root_offsets.push(write_cell_tree(writer, &mut offset, cell.clone())?);
    }

    let end = writer.stream_position()?;
    writer.seek(std::io::SeekFrom::Start(root_offsets_start))?;
    for offset in root_offsets {
        writer.write_u32_be(offset)?;
    }
    writer.seek(std::io::SeekFrom::Start(end))?;
    Ok(())
}

fn write_cell_tree<W: Write>(
    writer: &mut W,
    offset: &mut u32,
    cell: Cell,
) -> crate::Result<Offset> {
    struct Processing {
        cell: Cell,
        children_processed: usize,
        children_count: usize,
        child_offsets: [u32; 4],
    }

    impl Processing {
        fn new(cell: Cell) -> Self {
            let children_count = cell.references_count();
            Self { cell, children_processed: 0, children_count, child_offsets: [0u32; 4] }
        }
    }

    let mut stack = Vec::new();
    let mut return_offset = 0;

    stack.push(Processing::new(cell));

    while let Some(current) = stack.last_mut() {
        if current.children_processed < current.children_count {
            // Still need to process next child
            let child = Processing::new(current.cell.reference(current.children_processed)?);
            stack.push(child);
        } else {
            // All children processed now write the current cell
            let raw_data = current.cell.raw_data()?;
            let cell_offset = *offset;

            if cell::is_big_cell(raw_data) {
                write_big_cell(writer, offset, &current.cell, raw_data)?;
            } else {
                write_non_big_cell(
                    writer,
                    offset,
                    &current.cell,
                    raw_data,
                    &current.child_offsets,
                    current.children_count,
                )?;
            }

            stack.pop();
            return_offset = cell_offset;

            if let Some(parent) = stack.last_mut() {
                parent.child_offsets[parent.children_processed] = cell_offset;
                parent.children_processed += 1;
            }
        }
    }

    Ok(return_offset)
}

fn write_big_cell<W: Write>(
    writer: &mut W,
    offset: &mut u32,
    cell: &Cell,
    raw_data: &[u8],
) -> crate::Result<()> {
    writer.write_all(raw_data)?;
    *offset += raw_data.len() as u32;
    writer.write_all(cell.hash(0).as_slice())?;
    *offset += SHA256_SIZE as u32;
    Ok(())
}

fn write_non_big_cell<W: Write>(
    writer: &mut W,
    offset: &mut u32,
    cell: &Cell,
    raw_data: &[u8],
    child_offsets: &[u32; 4],
    child_count: usize,
) -> crate::Result<()> {
    if cell::store_hashes(raw_data) {
        let len = cell::full_len(raw_data);
        writer.write_all(&raw_data[0..len])?;
        *offset += len as u32;
    } else {
        write_with_hashes(writer, offset, cell, raw_data)?;
    }
    #[allow(clippy::needless_range_loop)]
    for i in 0..child_count {
        writer.write_u32_be(child_offsets[i])?;
    }
    writer.write_u32_be(u32::try_from(cell.tree_cell_count())?)?;
    writer.write_u32_be(u32::try_from(cell.tree_bits_count())?)?;
    *offset += (child_count * OFFSET_SIZE + 4 + 4) as u32;
    Ok(())
}

fn write_with_hashes<W: Write>(
    writer: &mut W,
    offset: &mut u32,
    cell: &Cell,
    raw_data: &[u8],
) -> crate::Result<()> {
    writer.write_u8(raw_data[0] | cell::HASHES_D1_FLAG)?;
    writer.write_u8(raw_data[1])?;

    let hashes_count: usize;
    if cell::cell_type(raw_data) == CellType::PrunedBranch {
        hashes_count = 1;
        writer.write_all(cell.repr_hash().as_slice())?;
        writer.write_all(&cell.repr_depth().to_be_bytes())?;
    } else {
        hashes_count = cell::hashes_count(raw_data);
        let mask = cell.level_mask().mask();
        let levels = (0..=3).filter(|&i| i == 0 || mask & (1 << (i - 1)) != 0);
        for i in levels.clone() {
            writer.write_all(cell.hash(i).as_slice())?;
        }
        for i in levels {
            writer.write_all(&cell.depth(i).to_be_bytes())?;
        }
    }
    let data = cell::cell_data(raw_data);
    writer.write_all(data)?;
    *offset += (2 + hashes_count * (DEPTH_SIZE + SHA256_SIZE) + data.len()) as u32;
    Ok(())
}

pub fn read_boc3_bytes(data: Arc<Vec<u8>>, boc_offset: usize) -> crate::Result<Vec<Cell>> {
    read_boc3_with_limits(data, boc_offset, cell::MAX_SAFE_DEPTH, &|| false)
}

pub(crate) fn read_boc3_with_limits(
    data: Arc<Vec<u8>>,
    boc_offset: usize,
    max_depth: u16,
    abort: &dyn Fn() -> bool,
) -> crate::Result<Vec<Cell>> {
    crate::boc::check_abort(abort)?;
    let Some(buf) = data.get(boc_offset..) else {
        fail!("Invalid BOC3 offset");
    };
    if get_u32_checked(buf, 0)? != BOC_V3_TAG {
        fail!("Invalid BOC3 magic");
    }
    let count = get_u32_checked(buf, 4)? as usize;
    if count == 0 || count > crate::boc::MAX_ROOTS_COUNT || count > (buf.len() - 8) / OFFSET_SIZE {
        fail!("Invalid BOC3 root count");
    }
    let base = Offset::try_from(boc_offset)?;
    let mut roots = Vec::with_capacity(count);
    let mut last = 0;
    for i in 0..count {
        let offset = get_u32_checked(buf, 8 + i * OFFSET_SIZE)?;
        if offset as usize >= buf.len() || base.checked_add(offset).is_none() {
            fail!("Invalid BOC3 root offset");
        }
        last = last.max(offset);
        roots.push(offset);
    }

    // The writer emits children before parents. Only completed records can
    // be referenced, so every edge points to a cell boundary and is acyclic.
    let mut starts = std::collections::HashSet::new();
    let mut pos = 8 + count * OFFSET_SIZE;
    while pos <= last as usize {
        crate::boc::check_abort(abort)?;
        let raw = &buf[pos..];
        cell::check_cell_buf(raw, true)?;
        let len = cell::full_len(raw);
        let size = if cell::is_big_cell(raw) {
            if raw.get(len..len + SHA256_SIZE)
                != Some(crate::sha256_digest(cell::cell_data(raw)).as_slice())
            {
                fail!("Invalid BOC3 big cell hash");
            }
            len + SHA256_SIZE
        } else {
            let size = stats_offset(raw) + 8;
            if !cell::store_hashes(raw)
                || raw.len() < size
                || (raw[1] & 1 != 0 && raw[len - 1] & 0x7f == 0)
                || (cell::exotic(raw) && cell::cell_type(raw) == CellType::Ordinary)
                || (cell::cell_type(raw) == CellType::External && cell::level(raw) != 0)
            {
                fail!("Invalid BOC3 cell record");
            }
            let mut refs = smallvec::SmallVec::new();
            for i in 0..cell::refs_count(raw) {
                let child = get_u32_checked(raw, len + i * OFFSET_SIZE)?;
                if !starts.contains(&child) {
                    fail!("Invalid BOC3 child offset");
                }
                refs.push(Cell::with_boc3(Boc3Cell::new(data.clone(), base, child)));
            }
            let (cells, bits) =
                cell::DataCell::validate_boc3(&data, boc_offset + pos, refs, max_depth)?;
            if cells != get_u32_checked(raw, size - 8)? as u64
                || bits != get_u32_checked(raw, size - 4)? as u64
            {
                fail!("Invalid BOC3 cell counters");
            }
            size
        };
        starts.insert(pos as Offset);
        pos += size;
    }
    if pos != buf.len() {
        fail!("Trailing bytes after BOC3 roots");
    }
    if roots.iter().any(|offset| !starts.contains(offset)) {
        fail!("Invalid BOC3 root boundary");
    }
    Ok(roots
        .into_iter()
        .map(|offset| Cell::with_boc3(Boc3Cell::new(data.clone(), base, offset)))
        .collect())
}

fn get_u32_checked(buf: &[u8], offset: usize) -> crate::Result<u32> {
    if buf.len().saturating_sub(offset) >= 4 {
        let mut offset_buf = [0u8; 4];
        offset_buf.copy_from_slice(&buf[offset..offset + 4]);
        Ok(u32::from_be_bytes(offset_buf))
    } else {
        fail!("Failed to get offset: buf len less than 4")
    }
}

#[derive(Clone)]
pub struct Boc3Cell {
    data: Arc<Vec<u8>>,
    boc_offset: Offset,
    cell_offset: Offset,
}

impl Boc3Cell {
    pub fn new(data: Arc<Vec<u8>>, boc_offset: Offset, cell_rel_offset: Offset) -> Self {
        Self { data, boc_offset, cell_offset: boc_offset + cell_rel_offset }
    }

    fn unbounded_raw_data(&self) -> &[u8] {
        &self.data[self.cell_offset as usize..]
    }

    fn bounded_raw_data(&self) -> &[u8] {
        let unbounded = self.unbounded_raw_data();
        &unbounded[..cell::full_len(unbounded)]
    }

    pub(crate) fn data(&self) -> &[u8] {
        cell::cell_data(self.unbounded_raw_data())
    }

    pub(crate) fn raw_data(&self) -> crate::Result<&[u8]> {
        Ok(self.bounded_raw_data())
    }

    pub(crate) fn bit_length(&self) -> usize {
        cell::bit_len(self.unbounded_raw_data())
    }

    pub(crate) fn references_count(&self) -> usize {
        cell::refs_count(self.unbounded_raw_data())
    }

    pub(crate) fn reference(&self, index: usize) -> crate::Result<Cell> {
        let raw_data = self.unbounded_raw_data();
        let refs_count = cell::refs_count(raw_data);
        if index >= refs_count {
            fail!("reference out of range, cells_count: {}, ref: {}", refs_count, index,)
        }
        let child_offset =
            get_u32_checked(raw_data, cell::full_len(raw_data) + index * OFFSET_SIZE)?;
        Ok(Cell::with_boc3(Boc3Cell::new(self.data.clone(), self.boc_offset, child_offset)))
    }

    pub(crate) fn cell_type(&self) -> CellType {
        cell::cell_type(self.unbounded_raw_data())
    }

    pub(crate) fn level_mask(&self) -> LevelMask {
        cell::level_mask(self.unbounded_raw_data())
    }

    pub(crate) fn hash(&self, index: usize) -> UInt256 {
        let raw_data = self.unbounded_raw_data();
        if cell::is_big_cell(raw_data) {
            let hash_offset = cell::full_len(raw_data);
            return raw_data[hash_offset..hash_offset + SHA256_SIZE].into();
        }
        let mut index = cell::level_mask(raw_data).calc_hash_index(index);
        let cell_type = cell::cell_type(raw_data);
        if cell_type == CellType::PrunedBranch {
            // pruned cell stores all hashes (except representation) in data
            if index != cell::level(raw_data) as usize {
                let offset = 1 + 1 + index * SHA256_SIZE;
                return cell::cell_data(raw_data)[offset..offset + SHA256_SIZE].into();
            } else {
                index = 0;
            }
        }
        // external cell has only representation hash
        if cell_type == CellType::External {
            let offset = 1;
            return cell::cell_data(raw_data)[offset..offset + SHA256_SIZE].into();
        }
        cell::hash(raw_data, index).into()
    }

    pub(crate) fn depth(&self, index: usize) -> u16 {
        let cell_raw = self.unbounded_raw_data();
        if cell::is_big_cell(cell_raw) {
            return 0;
        }
        let mut index = cell::level_mask(cell_raw).calc_hash_index(index);
        let cell_type = cell::cell_type(cell_raw);
        if cell_type == CellType::PrunedBranch {
            // pruned cell stores all hashes (except representation) in data
            if index != cell::level(cell_raw) as usize {
                let offset =
                    1 + 1 + (cell::level(cell_raw) as usize) * SHA256_SIZE + index * DEPTH_SIZE;
                let data = cell::cell_data(cell_raw);
                return ((data[offset] as u16) << 8) | (data[offset + 1] as u16);
            } else {
                index = 0;
            }
        }
        // external cell has only representation hash
        if cell_type == CellType::External {
            let offset = 1 + SHA256_SIZE;
            let data = cell::cell_data(cell_raw);
            return ((data[offset] as u16) << 8) | (data[offset + 1] as u16);
        }
        cell::depth(cell_raw, index)
    }

    pub(crate) fn store_hashes(&self) -> bool {
        true
    }

    pub(crate) fn tree_bits_count(&self) -> u64 {
        let raw_data = self.unbounded_raw_data();
        if cell::is_big_cell(raw_data) {
            cell::cell_data_len(raw_data) as u64 * 8
        } else {
            get_u32_checked(raw_data, stats_offset(raw_data) + 4).unwrap_or(0) as u64
        }
    }

    pub(crate) fn tree_cell_count(&self) -> u64 {
        let raw_data = self.unbounded_raw_data();
        if cell::is_big_cell(raw_data) {
            1
        } else {
            get_u32_checked(raw_data, stats_offset(raw_data)).unwrap_or(0) as u64
        }
    }
}

fn stats_offset(raw_data: &[u8]) -> usize {
    cell::full_len(raw_data) + cell::refs_count(raw_data) * OFFSET_SIZE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_invalid(bytes: &[u8]) {
        assert!(read_boc3_bytes(Arc::new(bytes.to_vec()), 0).is_err());
        assert!(crate::read_boc(bytes).is_err());
        assert!(crate::BocReader::new().read_inmem(Arc::new(bytes.to_vec())).is_err());
    }

    fn assert_ordinary_roundtrip(bytes: &[u8], expected: &Cell) {
        let decoded = crate::read_single_root_boc(bytes).unwrap();
        let ordinary = crate::write_boc(&decoded).unwrap();
        assert_eq!(&crate::read_single_root_boc(&ordinary).unwrap(), expected);
        let inmem = crate::BocReader::new().read_inmem(Arc::new(ordinary)).unwrap();
        assert_eq!(&inmem.withdraw_single_root().unwrap(), expected);
    }

    #[test]
    fn boc3_checks_counters_and_end_of_input() {
        let leaf = crate::BuilderData::with_raw(vec![42], 8).unwrap().into_cell().unwrap();
        let external = leaf.to_external().unwrap();
        for cell in [leaf, external] {
            let mut bytes = write_boc3_to_bytes(&[cell]).unwrap();
            let end = bytes.len();
            for index in [end - 8, end - 4] {
                bytes[index] ^= 1;
                assert_invalid(&bytes);
                bytes[index] ^= 1;
            }
            bytes.push(0);
            assert_invalid(&bytes);
        }
    }

    #[test]
    fn boc3_obeys_reader_depth_and_abort() {
        let mut builder = crate::BuilderData::new();
        builder.checked_append_reference(Cell::default()).unwrap();
        let root = builder.into_cell().unwrap();
        let bytes = write_boc3_to_bytes(std::slice::from_ref(&root)).unwrap();
        assert_ordinary_roundtrip(&bytes, &root);
        for in_memory in [false, true] {
            let read = |reader: crate::BocReader<'_>| {
                if in_memory {
                    reader.read_inmem(Arc::new(bytes.clone()))
                } else {
                    reader.read(&mut std::io::Cursor::new(&bytes))
                }
            };
            assert!(read(crate::BocReader::new().set_max_cell_depth(0)).is_err());
            assert!(read(crate::BocReader::new().set_max_cell_depth(1)).is_ok());
            let calls = std::cell::Cell::new(0);
            let abort = || {
                calls.set(calls.get() + 1);
                calls.get() == 3
            };
            assert!(read(crate::BocReader::new().set_abort(&abort)).is_err());
            assert_eq!(calls.get(), 3);
        }
    }

    #[test]
    fn boc3_external_metadata_and_default_depth_limit() {
        let external = crate::create_big_cell(&[1; 256]).unwrap().to_external().unwrap();
        let mut bytes = write_boc3_to_bytes(&[external]).unwrap();
        let record = 12;
        let hash = record + 2;
        let depth = hash + SHA256_SIZE;
        let payload = depth + DEPTH_SIZE;
        let embedded_depth = payload + 1 + SHA256_SIZE;
        for index in [hash, depth, payload + 1, embedded_depth] {
            bytes[index] ^= 1;
            assert_invalid(&bytes);
            bytes[index] ^= 1;
        }
        bytes[record] |= 1 << 5;
        assert_invalid(&bytes);
        bytes[record] &= !(1 << 5);
        for limit in [cell::MAX_SAFE_DEPTH, cell::MAX_SAFE_DEPTH + 1] {
            for index in [depth, embedded_depth] {
                bytes[index..index + DEPTH_SIZE].copy_from_slice(&limit.to_be_bytes());
            }
            if limit == cell::MAX_SAFE_DEPTH {
                assert_eq!(crate::read_single_root_boc(&bytes).unwrap().repr_depth(), limit);
            } else {
                assert_invalid(&bytes);
                assert!(
                    crate::BocReader::new()
                        .set_max_cell_depth(limit)
                        .read_inmem(Arc::new(bytes.clone()))
                        .is_ok()
                );
            }
        }
    }

    #[test]
    fn boc3_requires_hashes_and_valid_completion_tag() {
        let mut bare = write_boc3_to_bytes(&[Cell::default()]).unwrap();
        bare[12] &= !cell::HASHES_D1_FLAG;
        bare.drain(14..14 + SHA256_SIZE + DEPTH_SIZE);
        assert_invalid(&bare);

        let leaf = crate::BuilderData::with_raw(vec![0x80], 1).unwrap().into_cell().unwrap();
        let mut bytes = write_boc3_to_bytes(&[leaf]).unwrap();
        assert!(crate::read_boc(&bytes).is_ok());
        let payload = 12 + 2 + SHA256_SIZE + DEPTH_SIZE;
        for tag in [0, 0x80] {
            bytes[payload] = tag;
            assert_invalid(&bytes);
        }
    }

    #[test]
    fn boc3_root_must_start_at_a_record_boundary() {
        let mut bytes = write_boc3_to_bytes(&[Cell::default(), Cell::default()]).unwrap();
        let first = get_u32_checked(&bytes, 8).unwrap();
        bytes[8..12].copy_from_slice(&(first + 1).to_be_bytes());
        assert_invalid(&bytes);
    }

    #[test]
    fn boc3_checks_header_and_descriptors() {
        let bytes = write_boc3_to_bytes(&[Cell::default()]).unwrap();
        for (index, value) in
            [(0, 0), (7, 0), (7, 20), (11, 0), (11, 12 + 44), (12, 0), (12, 0x15), (12, 0x18)]
        {
            let mut bad = bytes.clone();
            bad[index] = value;
            assert!(read_boc3_bytes(Arc::new(bad), 0).is_err());
        }
        let mut oversized = BOC_V3_TAG.to_be_bytes().to_vec();
        oversized.extend((crate::boc::MAX_ROOTS_COUNT as u32 + 1).to_be_bytes());
        for _ in 0..=crate::boc::MAX_ROOTS_COUNT {
            oversized.extend(((crate::boc::MAX_ROOTS_COUNT as u32 + 1) * 4 + 8).to_be_bytes());
        }
        oversized.extend(&bytes[12..]);
        assert_invalid(&oversized);
    }

    #[test]
    fn boc3_checks_records_before_returning_roots() {
        let mut builder = crate::BuilderData::new();
        builder.checked_append_reference(Cell::default()).unwrap();
        let root = builder.into_cell().unwrap();
        let bytes = write_boc3_to_bytes(std::slice::from_ref(&root)).unwrap();
        assert_eq!(crate::read_single_root_boc(&bytes).unwrap(), root);
        for end in 0..bytes.len() {
            assert!(read_boc3_bytes(Arc::new(bytes[..end].to_vec()), 0).is_err());
        }
        let parent = get_u32_checked(&bytes, 8).unwrap() as usize;
        let link = parent + cell::full_len(&bytes[parent..]);
        for (index, value) in
            [(4, u32::MAX), (8, u32::MAX), (8, 13), (link, parent as u32), (link, 13)]
        {
            let mut bad = bytes.clone();
            bad[index..index + 4].copy_from_slice(&value.to_be_bytes());
            assert_invalid(&bad);
        }
        for index in [12 + 2, parent + 2, parent + 2 + SHA256_SIZE] {
            let mut bad = bytes.clone();
            bad[index] ^= 1;
            assert_invalid(&bad);
        }
        assert!(read_boc3_bytes(Arc::new(bytes), usize::MAX).is_err());
    }

    #[test]
    fn boc3_pruned_branch_with_sparse_mask() {
        let mut payload = vec![u8::from(CellType::PrunedBranch), 2];
        payload.extend([0; SHA256_SIZE + DEPTH_SIZE]);
        payload.push(0x80);
        let branch = Cell::with_data(
            cell::DataCell::with_params(
                smallvec::smallvec![],
                &payload,
                CellType::PrunedBranch,
                2,
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let mut builder = crate::BuilderData::new();
        builder.checked_append_reference(branch).unwrap();
        let root = builder.into_cell().unwrap();
        let mut bytes = write_boc3_to_bytes(std::slice::from_ref(&root)).unwrap();
        assert_eq!(crate::read_single_root_boc(&bytes).unwrap(), root);
        assert_ordinary_roundtrip(&bytes, &root);
        for index in [12 + 2, 12 + 2 + SHA256_SIZE] {
            bytes[index] ^= 1;
            assert_invalid(&bytes);
            bytes[index] ^= 1;
        }
    }

    #[test]
    fn boc3_multiple_roots_with_prefix() {
        let big = crate::create_big_cell(&[42; 256]).unwrap();
        let mut builder = crate::BuilderData::new();
        builder.checked_append_reference(big.clone()).unwrap();
        let roots = vec![builder.into_cell().unwrap(), big.clone(), big.to_external().unwrap()];
        let mut bytes = vec![0; 7];
        bytes.extend(write_boc3_to_bytes(&roots).unwrap());
        assert_eq!(read_boc3_bytes(Arc::new(bytes.clone()), 7).unwrap(), roots);
        bytes[7 + 8 + 4 * roots.len() + 4] ^= 1;
        assert!(read_boc3_bytes(Arc::new(bytes), 7).is_err());
    }
}
