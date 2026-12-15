use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use crate::ClientContext;
use crate::error::ClientError;
use crate::error::ClientResult;
use crate::net::Error;
use crate::net::ErrorCode;

mod validate;
pub use validate::validate_hex_id;

#[cfg(test)]
mod tests;

const API_VERSION: &str = "v2";

/// Fields of a BK error body copied to the top level of `ClientError.data`
/// when they are non-empty strings.
const STRING_FIELDS: [&str; 4] = ["account_id", "dapp_id", "thread_id", "block_id"];
/// Fields of a BK error body copied to the top level of `ClientError.data`
/// when they are unsigned integers.
const NUMBER_FIELDS: [&str; 2] = ["height", "state_timestamp"];

#[derive(Serialize, Deserialize, ApiType, Default, Clone, Debug)]
pub struct ParamsOfGetAccount {
    /// Account ID as a 64-character hex string (no 0x, no workchain).
    pub account_id: String,
    /// Dapp ID as a 64-character hex string (no 0x). Required.
    pub dapp_id: String,
}

#[derive(Serialize, Deserialize, ApiType, Default, Clone, Debug)]
pub struct ResultOfGetAccount {
    /// Account BOC, base64-encoded.
    pub boc: String,
    /// Dapp ID the account was read from. `params.dapp_id` when the server
    /// does not report it.
    pub dapp_id: String,
    /// Timestamp of the finalized state the account was read from.
    pub state_timestamp: Option<u64>,
    /// Account ID. `params.account_id` when the server does not report it.
    pub account_id: String,
    /// Thread of the finalized state the account was read from, 68 hex
    /// characters. Absent when the server does not report it.
    pub thread_id: Option<String>,
    /// Height of that state's block in `thread_id`. Absent when the server
    /// does not report it.
    pub height: Option<u64>,
}

#[derive(Deserialize)]
struct RawAccountResponse {
    boc: String,
    #[serde(default)]
    dapp_id: Option<String>,
    #[serde(default)]
    state_timestamp: Option<u64>,
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default)]
    thread_id: Option<String>,
    #[serde(default)]
    height: Option<u64>,
}

/// Returns the account state from the REST API (`GET /v2/account`).
///
/// Errors that tell what happened to the account:
///
/// - `AccountNotFound` (624): the finalized state of the account's thread has
///   no such account. `data` holds `account_id`, `dapp_id`, `thread_id`,
///   `height`, `block_id` and `state_timestamp` of that state, as far as the
///   server reports them.
/// - `StateUnavailable` (625): a 503, or a `code` of `state_unavailable` or
///   `bk_unavailable` on any status but 401. The server has no state to read
///   the account from right now. Retry later, with a bound on attempts:
///   block-manager also answers 503 when every BK fails for good.
///   `data.thread_id` names the thread when the server reports it.
/// - `NotFound` (622): a 404 that does not say `account_not_found`, from a
///   wrong route, a proxy or a server of an earlier release.
/// - `Unauthorized` (615): a 401, whatever its body.
/// - `InvalidServerResponse` (605): any other status, or a 200 response with a
///   missing or empty `boc`. A 200 response that is not JSON gives the client
///   error `HttpRequestParseError` (12).
///
/// Every error for a status other than 200 carries `data.http_status` and
/// `data.response_body`: the body as a JSON object or array, or as text
/// otherwise.
#[api_function]
pub async fn get_account(
    context: Arc<ClientContext>,
    params: ParamsOfGetAccount,
) -> ClientResult<ResultOfGetAccount> {
    validate_hex_id("account_id", &params.account_id)?;

    let server_link = context.get_server_link()?;
    let base = server_link.state().get_rest_api_endpoint().await;
    let account_url = |query: String| {
        let mut url = base.clone();
        url.set_path(&format!("{API_VERSION}/account"));
        url.set_query(Some(&query));
        url
    };

    validate_hex_id("dapp_id", &params.dapp_id)?;
    let value = server_link
        .http_get(account_url(format!(
            "account_id={}&dapp_id={}",
            params.account_id, params.dapp_id
        )))
        .await
        .map_err(|err| classify_get_account_error(err, &params))?;
    parse_get_account_response(value, &params)
}

/// What a failed `/v2/account` request says about the account.
#[derive(Debug, PartialEq, Eq)]
enum AccountLookupFailure {
    AccountNotFound,
    StateUnavailable,
}

fn lookup_failure(http_status: u64, body: Option<&Value>) -> Option<AccountLookupFailure> {
    let code = body.and_then(|body| body.get("code")).and_then(Value::as_str);
    match (http_status, code) {
        (404, Some("account_not_found")) => Some(AccountLookupFailure::AccountNotFound),
        (503, _) | (_, Some("state_unavailable" | "bk_unavailable")) => {
            Some(AccountLookupFailure::StateUnavailable)
        }
        _ => None,
    }
}

/// Turns a `NotFound` or `InvalidServerResponse` from `http_get` into
/// `AccountNotFound` or `StateUnavailable` when the response says so. Any
/// other error, `Unauthorized` among them, is returned as is.
fn classify_get_account_error(mut err: ClientError, params: &ParamsOfGetAccount) -> ClientError {
    if err.code() != ErrorCode::NotFound as u32
        && err.code() != ErrorCode::InvalidServerResponse as u32
    {
        return err;
    }
    let Some(http_status) = err.data().get("http_status").and_then(Value::as_u64) else {
        return err;
    };
    let body = err.data().get("response_body").cloned();
    let Some(failure) = lookup_failure(http_status, body.as_ref()) else {
        return err;
    };

    // A field of an unexpected type, `null` among them, is left out rather
    // than handed on under a documented name.
    let body_field = |name: &str| body.as_ref().and_then(|body| body.get(name)).cloned();
    let data = err.data_mut();
    for field in STRING_FIELDS {
        if let Some(value) = body_field(field).filter(|v| v.as_str().is_some_and(|s| !s.is_empty()))
        {
            data[field] = value;
        }
    }
    for field in NUMBER_FIELDS {
        if let Some(value) = body_field(field).filter(Value::is_u64) {
            data[field] = value;
        }
    }
    for (field, fallback) in [("account_id", &params.account_id), ("dapp_id", &params.dapp_id)] {
        if data.get(field).is_none() {
            data[field] = fallback.as_str().into();
        }
    }

    let field = |name: &str| err.data().get(name).map(display_value);
    let mut message = match failure {
        AccountLookupFailure::AccountNotFound => format!(
            "Account not found: account_id {}, dapp_id {}",
            field("account_id").unwrap_or_default(),
            field("dapp_id").unwrap_or_default(),
        ),
        AccountLookupFailure::StateUnavailable => {
            format!("Account state is unavailable, retry later: HTTP {http_status}")
        }
    };
    for name in ["thread_id", "height"] {
        if let Some(value) = field(name) {
            message.push_str(&format!(", {name} {value}"));
        }
    }
    // The server's own words; a body without them (a proxy's page, say) is
    // quoted instead, so the message alone tells a proxy from a BK.
    match body.as_ref().and_then(|body| body.get("message")).and_then(Value::as_str) {
        Some(server_message) => message.push_str(&format!(". Server: {server_message}")),
        None => {
            if let Some(excerpt) =
                body.as_ref().and_then(|body| Error::response_excerpt(&display_value(body)))
            {
                message.push_str(&format!(", response: {excerpt}"));
            }
        }
    }

    err.set_code(match failure {
        AccountLookupFailure::AccountNotFound => ErrorCode::AccountNotFound,
        AccountLookupFailure::StateUnavailable => ErrorCode::StateUnavailable,
    } as u32);
    err.set_message(message);
    err
}

/// A JSON value for a message: strings without quotes.
fn display_value(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn parse_get_account_response(
    value: Value,
    params: &ParamsOfGetAccount,
) -> ClientResult<ResultOfGetAccount> {
    // Keep the parser's own complaint. This is the only account-read path
    // now that the v2 branch is gone, so "can not be parsed" on its own would
    // leave a malformed response with nothing to debug from.
    let raw: RawAccountResponse = serde_json::from_value(value).map_err(|err| {
        ClientError::with_code_message(
            ErrorCode::InvalidServerResponse as u32,
            format!("Server response can not be parsed: {err}"),
        )
    })?;

    // A missing account is a 404 `account_not_found`, never a 200: an empty
    // `boc` is a broken response, not an account to hand back.
    if raw.boc.trim().is_empty() {
        return Err(ClientError::with_code_message(
            ErrorCode::InvalidServerResponse as u32,
            "Server response has an empty `boc`".to_owned(),
        ));
    }

    // Defensive: a v3 server is expected to echo `account_id` and `dapp_id`.
    // If it does not, fill from `params` rather than returning empty strings
    // inside a successful result. Covered by
    // `get_account_fills_ids_when_server_omits_them`.
    Ok(ResultOfGetAccount {
        boc: raw.boc,
        state_timestamp: raw.state_timestamp,
        account_id: raw
            .account_id
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| params.account_id.clone()),
        dapp_id: raw.dapp_id.filter(|s| !s.is_empty()).unwrap_or_else(|| params.dapp_id.clone()),
        thread_id: raw.thread_id.filter(|s| !s.is_empty()),
        height: raw.height,
    })
}
