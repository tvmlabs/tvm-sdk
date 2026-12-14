// 2022-2025 (c) Copyright Contributors to the GOSH DAO. All rights reserved.
//

use std::fmt::Display;

use serde_json::Value;

use crate::client::FetchResult;
use crate::error::ClientError;
use crate::error::format_time;

#[derive(ApiType)]
pub enum ErrorCode {
    QueryFailed = 601,
    SubscribeFailed = 602,
    WaitForFailed = 603,
    GetSubscriptionResultFailed = 604,
    InvalidServerResponse = 605,
    ClockOutOfSync = 606,
    WaitForTimeout = 607,
    GraphqlError = 608,
    NetworkModuleSuspended = 609,
    WebsocketDisconnected = 610,
    NotSupported = 611,
    NoEndpointsProvided = 612,
    GraphqlWebsocketInitError = 613,
    NetworkModuleResumed = 614,
    Unauthorized = 615,
    QueryTransactionTreeTimeout = 616,
    GraphqlConnectionError = 617,
    WrongWebscoketProtocolSequence = 618,
    ParseUrlFailed = 619,
    ModifyUrlFailed = 620,
    SendMessageFailed = 621,
    NotFound = 622,
    AllAttemptsFailed = 623,
    /// The account is not in the finalized state of its thread. Returned by
    /// `account.get_account`; `data` names that state.
    AccountNotFound = 624,
    /// The server has no state to read the account from right now. Returned by
    /// `account.get_account`; retry later, with a bound on attempts.
    StateUnavailable = 625,
}

/// Longest part of a response body quoted in an error message. The whole body
/// is in `data.response_body`.
const RESPONSE_EXCERPT_MAX_CHARS: usize = 512;

pub struct Error;

fn error(code: ErrorCode, message: String) -> ClientError {
    ClientError::with_code_message(code as u32, message)
}

/// The body as a JSON object or array, or as text otherwise: a text body that
/// happens to parse as a number or `null` stays text.
fn response_body_value(body: &str) -> Value {
    match serde_json::from_str::<Value>(body) {
        Ok(value @ (Value::Object(_) | Value::Array(_))) => value,
        _ => Value::String(body.to_owned()),
    }
}

impl Error {
    pub(crate) fn unauthorized(response: &FetchResult) -> ClientError {
        let message = match serde_json::from_str(&response.body) {
            Err(_) => response.body.clone(),
            Ok(value) => match Self::try_extract_graphql_error(&value) {
                Some(err) => err.message().to_string(),
                None => response.body.clone(),
            },
        };
        error(ErrorCode::Unauthorized, message)
    }

    pub fn try_extract_graphql_error(value: &Value) -> Option<ClientError> {
        let errors = if let Some(payload) = value.get("payload") {
            payload.get("errors")
        } else {
            value.get("errors")
        };

        if let Some(errors) = errors {
            if let Some(errors) = errors.as_array() {
                return Some(Self::graphql_server_error(None, errors));
            }
        }

        None
    }

    pub fn try_extract_send_messages_error(resp_body: &Value) -> Option<ClientError> {
        let error = resp_body.get("error")?;
        if error.is_null() {
            return None;
        }

        let mut client_error = Self::send_message_server_error(error);

        if let Some(bm_data) = resp_body.get("ext_message_token") {
            if let Some(entry) = client_error
                .data_mut()
                .as_object_mut()
                .and_then(|obj| obj.get_mut("ext_message_token"))
            {
                *entry = bm_data.clone();
            }

            if client_error.data().get("ext_message_token").is_none() {
                client_error.data_mut()["ext_message_token"] = bm_data.clone();
            }
        }

        Some(client_error)
    }

    pub fn queries_query_failed(mut err: ClientError) -> ClientError {
        if err.code() != ErrorCode::Unauthorized as u32 {
            err.set_code(ErrorCode::QueryFailed as u32);
        }
        err.set_message(format!("Query failed: {}", err));
        err
    }

    pub fn queries_subscribe_failed(mut err: ClientError) -> ClientError {
        if err.code() != ErrorCode::Unauthorized as u32 {
            err.set_code(ErrorCode::SubscribeFailed as u32);
        }
        err.set_message(format!("Subscribe failed: {}", err));
        err
    }

    pub fn queries_wait_for_failed(
        mut err: ClientError,
        filter: Option<Value>,
        timestamp: u32,
    ) -> ClientError {
        if err.code() != ErrorCode::Unauthorized as u32
            && err.code() != ErrorCode::WaitForTimeout as u32
        {
            err.set_code(ErrorCode::WaitForFailed as u32);
        }
        err.set_message(format!("WaitFor failed: {}", err));
        err.data_mut()["filter"] = filter.into();
        err.data_mut()["timestamp"] = format_time(timestamp).into();
        err
    }

    pub fn queries_get_subscription_result_failed<E: Display>(err: E) -> ClientError {
        error(
            ErrorCode::GetSubscriptionResultFailed,
            format!("Receive subscription result failed: {}", err),
        )
    }

    pub fn invalid_server_response<E: Display>(err: E) -> ClientError {
        error(ErrorCode::InvalidServerResponse, format!("Invalid server response: {}", err))
    }

    pub fn wait_for_timeout() -> ClientError {
        error(
            ErrorCode::WaitForTimeout,
            "wait_for operation did not return anything during the specified timeout".to_owned(),
        )
    }

    fn try_get_error_details(
        server_errors: &[Value],
    ) -> (Option<String>, Option<i64>, Option<Value>) {
        for error in server_errors.iter() {
            if let Some(message) = error["message"].as_str() {
                let code = error["extensions"]["exception"]["code"]
                    .as_i64()
                    .or_else(|| error["extensions"]["code"].as_i64());
                return (Some(message.to_string()), code, Some(error.clone()));
            }
        }
        (None, None, None)
    }

    pub fn send_message_server_error(orig_error: &Value) -> ClientError {
        let message = if let Some(message) = orig_error["message"].as_str() {
            message.to_string()
        } else {
            "Unknown error".to_string()
        };

        let mut err = error(ErrorCode::SendMessageFailed, message.clone());
        if let Some(code) = orig_error.get("code") {
            err.data_mut()["node_error"]["extensions"]["code"] = code.clone();
        }
        if let Some(message) = orig_error.get("message") {
            err.data_mut()["node_error"]["extensions"]["message"] = message.clone();
        }
        if let Some(data) = orig_error.get("data") {
            err.data_mut()["node_error"]["extensions"]["details"] = data.clone();
        }

        err
    }

    pub fn graphql_server_error(operation: Option<&str>, errors: &[Value]) -> ClientError {
        let (message, code, details) = Self::try_get_error_details(errors);
        let message = match (operation, message) {
            (None, None) => "Graphql server returned error.".to_string(),
            (None, Some(message)) => format!("Graphql server returned error: {}.", message),
            (Some(operation), None) => format!("Graphql {} error.", operation),
            (Some(operation), Some(message)) => {
                format!("Graphql {} error: {}.", operation, message)
            }
        };
        let mut err = error(ErrorCode::GraphqlError, message);

        if let Some(code) = code {
            err.data_mut()["server_code"] = code.into();
        }

        if let Some(mut node_error) = details {
            if node_error["extensions"]["code"].is_string()
                && node_error["extensions"]["details"].is_object()
            {
                if let Value::Object(ref mut map) = node_error {
                    map.remove("locations");
                    map.remove("path");
                }
                err.data_mut()["node_error"] = node_error;
            }
        }

        err
    }

    pub fn graphql_connection_error(errors: &[Value]) -> ClientError {
        let mut err = Self::graphql_server_error(Some("connection"), errors);
        err.set_code(ErrorCode::GraphqlConnectionError as u32);
        err
    }

    pub fn websocket_disconnected<E: Display>(err: E) -> ClientError {
        error(
            ErrorCode::WebsocketDisconnected,
            format!("Websocket unexpectedly disconnected: {}", err),
        )
    }

    pub fn network_module_suspended() -> ClientError {
        error(ErrorCode::NetworkModuleSuspended, "Network module is suspended".to_owned())
    }

    pub fn not_supported(request: &str) -> ClientError {
        error(
            ErrorCode::NotSupported,
            format!("Server does not support the following request: {}", request),
        )
    }

    pub fn no_endpoints_provided() -> ClientError {
        error(ErrorCode::NoEndpointsProvided, "No endpoints provided".to_owned())
    }

    pub fn graphql_websocket_init_error(mut err: ClientError) -> ClientError {
        err.set_code(ErrorCode::GraphqlWebsocketInitError as u32);
        err.set_message(format!("GraphQL websocket init failed: {}", err));
        err
    }

    pub fn network_module_resumed() -> ClientError {
        error(ErrorCode::NetworkModuleResumed, "Network module has been resumed".to_owned())
    }

    pub fn query_transaction_tree_timeout(timeout: u32) -> ClientError {
        let mut err = error(
            ErrorCode::QueryTransactionTreeTimeout,
            "Query transaction tree failed: some messages has not appeared during the timeout. Possible reason: sync problems on server side.".to_owned(),
        );
        *err.data_mut() = json!({ "timeout": timeout });
        err
    }

    pub fn wrong_ws_protocol_sequence(err: &str) -> ClientError {
        error(
            ErrorCode::WrongWebscoketProtocolSequence,
            format!("Wrong webscoket protocol sequence: {}", err),
        )
    }

    pub fn parse_url_failed<E: Display>(err: E) -> ClientError {
        error(ErrorCode::ParseUrlFailed, format!("Failed to parse url: {}", err))
    }

    pub fn modify_url_failed(err: &str) -> ClientError {
        error(ErrorCode::ParseUrlFailed, format!("Failed to modify url: {}", err))
    }

    pub fn not_found(err: &str) -> ClientError {
        error(ErrorCode::NotFound, format!("Not found: {}", err))
    }

    /// A response body cut to `RESPONSE_EXCERPT_MAX_CHARS` characters for an
    /// error message, `None` if blank.
    pub(crate) fn response_excerpt(body: &str) -> Option<String> {
        let body = body.trim();
        if body.is_empty() {
            return None;
        }
        Some(match body.char_indices().nth(RESPONSE_EXCERPT_MAX_CHARS) {
            Some((cut, _)) => format!("{}…", &body[..cut]),
            None => body.to_owned(),
        })
    }

    /// Error for a REST GET of `url` answered with a status other than 200:
    /// `Unauthorized` for 401, `NotFound` for 404, `InvalidServerResponse`
    /// otherwise. `data.http_status` is the status, `data.response_body` the
    /// body: a JSON object or array, or the text as is otherwise.
    pub(crate) fn http_get_failed(url: &str, response: &FetchResult) -> ClientError {
        let mut err = match response.status {
            401 => Self::unauthorized(response),
            404 => {
                let mut message = format!("Resource not found: {url}");
                if let Some(excerpt) = Self::response_excerpt(&response.body) {
                    message.push_str(&format!(", response: {excerpt}"));
                }
                Self::not_found(&message)
            }
            _ => Self::invalid_server_response(&response.body),
        };
        err.data_mut()["http_status"] = response.status.into();
        err.data_mut()["response_body"] = response_body_value(&response.body);
        err
    }

    pub fn all_attempts_failed(err: Option<ClientError>) -> ClientError {
        let err_msg = match err {
            Some(e) => format!(" Last error: {}", e),
            None => "".to_string(),
        };
        error(ErrorCode::AllAttemptsFailed, format!("All attempts failed.{}", err_msg))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn test_try_extract_send_messages_error_wrong_producer() {
        let input = json!({
            "result": null,
            "error": {
                "code": "WRONG_PRODUCER",
                "message": "Resend message to the active Block Producer",
                "data": {
                    "producers": ["15.204.30.84"],
                    "message_hash": "77ac2790a7a20d90572c3c27c7725d0e0195440664d6bd7925a19fbe23ff3315",
                    "exit_code": null,
                    "current_time": "1748084498461",
                    "thread_id": "00000000000000000000000000000000000000000000000000000000000000000000"
                }
            },
            "ext_message_token": {
                "unsigned": "1758820230831",
                "signature": "55dea88bd54c90dd6964be91b52377a91dad18d1c42b2b4d7258411a7ae05bdb2d46b5fd80af884d5c4b8de268fc34c7e1e512eae985b5d82b000b929c7a1008",
                "issuer": {
                    "bm": "e0c946c35553918996f3c4dfe71c142488c1985e3920201174f38f5d814580cb"
                }
            }
        });

        let result = Error::try_extract_send_messages_error(&input);
        assert!(result.is_some());

        let client_error = result.unwrap();

        assert_eq!(client_error.code(), ErrorCode::SendMessageFailed as u32);
        assert_eq!(client_error.message(), "Resend message to the active Block Producer");

        let token = client_error.data().get("ext_message_token");
        assert!(token.is_some());
        assert!(token.unwrap().get("issuer").is_some());

        let extensions = client_error.data().get("node_error").and_then(|v| v.get("extensions"));
        assert!(extensions.is_some());

        assert_eq!(
            extensions.unwrap().get("code").and_then(|v| v.as_str()),
            Some("WRONG_PRODUCER")
        );
    }

    fn response(status: u16, body: &str) -> FetchResult {
        FetchResult {
            status,
            headers: Default::default(),
            body: body.to_owned(),
            url: "http://bm/v2/account".to_owned(),
            remote_address: None,
        }
    }

    #[test]
    fn http_get_failed_quotes_a_bounded_excerpt_of_a_404_body() {
        // Multi-byte characters: the cut must fall on a character boundary.
        let body = "я".repeat(RESPONSE_EXCERPT_MAX_CHARS + 100);
        let err = Error::http_get_failed("http://bm/v2/account", &response(404, &body));

        assert_eq!(err.code(), ErrorCode::NotFound as u32);
        let expected = format!("{}…", "я".repeat(RESPONSE_EXCERPT_MAX_CHARS));
        assert!(err.message().ends_with(&format!("response: {expected}")), "{}", err.message());
        // The message is cut, `data` is not.
        assert_eq!(err.data()["response_body"], body);
        assert_eq!(err.data()["http_status"], 404);
    }

    #[test]
    fn http_get_failed_leaves_an_empty_404_body_out_of_the_message() {
        let err = Error::http_get_failed("http://bm/v2/account", &response(404, ""));
        assert_eq!(err.message(), "Not found: Resource not found: http://bm/v2/account");
        assert_eq!(err.data()["response_body"], "");
    }

    #[test]
    fn http_get_failed_keeps_only_objects_and_arrays_as_json() {
        for text in ["404", "null", "\"quoted\"", "Bad Gateway"] {
            let err = Error::http_get_failed("http://bm/v2/account", &response(502, text));
            assert_eq!(err.data()["response_body"], text, "body {text}");
        }
        let err = Error::http_get_failed(
            "http://bm/v2/account",
            &response(500, r#"{"code":"internal"}"#),
        );
        assert_eq!(err.data()["response_body"], json!({ "code": "internal" }));
        let err = Error::http_get_failed("http://bm/v2/account", &response(500, "[1]"));
        assert_eq!(err.data()["response_body"], json!([1]));
    }

    #[test]
    fn test_try_extract_send_messages_error_token_expired() {
        let input = json!({
            "result": null,
            "error": {
                "code": "TOKEN_EXPIRED",
                "message": "BM token expired",
                "data": null
            }
        });

        let result = Error::try_extract_send_messages_error(&input);
        assert!(result.is_some());

        let client_error = result.unwrap();

        assert_eq!(client_error.code(), ErrorCode::SendMessageFailed as u32);
        assert_eq!(client_error.message(), "BM token expired");

        let bm = client_error.data().get("block_manager");
        assert!(bm.is_none());

        let extensions = client_error.data().get("node_error").and_then(|v| v.get("extensions"));
        assert!(extensions.is_some());

        assert_eq!(extensions.unwrap().get("code").and_then(|v| v.as_str()), Some("TOKEN_EXPIRED"));
    }
}
