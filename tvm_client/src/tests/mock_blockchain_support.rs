use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use serde::Deserialize;
use serde_json::Value;
use serde_json::json;
use tokio::task::JoinHandle;

pub(super) const TEST_ACCOUNT_ID: &str =
    "1111111111111111111111111111111111111111111111111111111111111111";
pub(super) const TEST_DAPP_ID: &str =
    "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
pub(super) const TEST_BAD_JSON_ACCOUNT_ID: &str =
    "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
pub(super) const TEST_NOT_JSON_ACCOUNT_ID: &str =
    "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
pub(super) const TEST_PLAIN_404_ACCOUNT_ID: &str =
    "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
pub(super) const TEST_THREAD_ID: &str =
    "00000000000000000000000000000000000000000000000000000000000000000001";
const TEST_BLOCK_ID: &str = "7777777777777777777777777777777777777777777777777777777777777777";

#[derive(Clone)]
struct MockState {
    version: String,
}

pub struct MockBlockchain {
    endpoint: String,
    handle: JoinHandle<()>,
}

impl MockBlockchain {
    pub async fn start() -> Self {
        let state = MockState { version: "1.2.3".to_owned() };
        let app = Router::new()
            .route("/graphql", get(info).post(graphql))
            .route("/v2/account", get(account))
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        Self { endpoint: format!("http://{}", addr), handle }
    }

    pub fn endpoint(&self) -> String {
        self.endpoint.clone()
    }
}

impl Drop for MockBlockchain {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

async fn info(State(state): State<MockState>) -> Json<Value> {
    Json(info_response(&state))
}

async fn graphql(
    State(state): State<MockState>,
    Json(body): Json<Value>,
) -> axum::response::Response {
    let query = body.get("query").and_then(Value::as_str).unwrap_or_default();
    let body_text = body.to_string();

    if query.contains("forceUnauthorized") {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }

    if query.contains("forceHttp404") {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }

    if query.contains("forceMalformedJson") {
        return (StatusCode::OK, "not-json").into_response();
    }

    if query.contains("forceGraphqlError") {
        return Json(json!({
            "errors": [{
                "message": "forced graphql failure",
                "extensions": { "exception": { "code": 777 } }
            }]
        }))
        .into_response();
    }

    if query.contains("forcePayloadGraphqlError") {
        return Json(json!({
            "payload": {
                "errors": [{
                    "message": "forced payload graphql failure",
                    "extensions": { "code": 778 }
                }]
            }
        }))
        .into_response();
    }

    if query.contains("aggregateBlocks") {
        if body_text.contains("bad-aggregate") {
            return Json(json!({ "data": { "aggregateBlocks": { "count": "2" } } }))
                .into_response();
        }
        return Json(json!({ "data": { "aggregateBlocks": ["2"] } })).into_response();
    }

    if query.contains("counterparties") {
        let after_second = body_text.contains("cursor-2");
        let result = if after_second {
            json!([
                {
                    "counterparty": "0:counterparty-3",
                    "last_message_id": "message-3",
                    "cursor": "cursor-3"
                }
            ])
        } else {
            json!([
                {
                    "counterparty": "0:counterparty-1",
                    "last_message_id": "message-1",
                    "cursor": "cursor-1"
                },
                {
                    "counterparty": "0:counterparty-2",
                    "last_message_id": "message-2",
                    "cursor": "cursor-2"
                }
            ])
        };
        return Json(json!({ "data": { "counterparties": result } })).into_response();
    }

    if query.contains("blocks") {
        if query.contains("timeout") {
            if body_text.contains("777") {
                return Json(json!({ "data": { "blocks": [] } })).into_response();
            }
            return Json(json!({
                "data": {
                    "blocks": [
                        {
                            "id": "mock-wait-block",
                            "seq_no": 2
                        }
                    ]
                }
            }))
            .into_response();
        }
        if body_text.contains("999") {
            return Json(json!({ "data": { "blocks": [] } })).into_response();
        }
        if body_text.contains("13") {
            return Json(json!({ "data": { "blocks": { "id": "not-an-array" } } })).into_response();
        }
        if body_text.contains("42") {
            return Json(json!({ "data": { "other": [] } })).into_response();
        }
        return Json(json!({
            "data": {
                "blocks": [
                    { "id": "mock-block-1", "seq_no": 1 }
                ]
            }
        }))
        .into_response();
    }

    Json(info_response(&state)).into_response()
}

#[derive(Deserialize)]
struct AccountParamsV3 {
    account_id: String,
    dapp_id: String,
}

async fn account(
    headers: HeaderMap,
    query: axum::extract::Query<serde_json::Value>,
) -> axum::response::Response {
    let auth = headers.get("Authorization").and_then(|value| value.to_str().ok());
    let query = query.0;

    let params = match serde_json::from_value::<AccountParamsV3>(query) {
        Ok(p) => p,
        Err(_) => return (StatusCode::BAD_REQUEST, "Invalid parameters").into_response(),
    };

    handle_account_v3(&params.account_id, &params.dapp_id, auth)
}

fn handle_account_v3(
    account_id: &str,
    dapp_id: &str,
    auth: Option<&str>,
) -> axum::response::Response {
    match (account_id, dapp_id, auth) {
        (a, d, Some("Bearer secret")) if a == TEST_ACCOUNT_ID && d == TEST_DAPP_ID => Json(json!({
            "boc": "te6ccAAS",
            "dapp_id": TEST_DAPP_ID,
            "state_timestamp": 1_700_000_001_u64,
            "account_id": TEST_ACCOUNT_ID
        }))
        .into_response(),
        // Test case: not found - a BK with typed errors answers 404 with
        // `code` `account_not_found` and the state it looked in
        (
            "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
            _,
            Some("Bearer secret"),
        ) => (
            StatusCode::NOT_FOUND,
            Json(json!({
                "code": "account_not_found",
                "message": "Account not found",
                "account_id": account_id,
                "dapp_id": dapp_id,
                "thread_id": TEST_THREAD_ID,
                "height": 7_u64,
                "block_id": TEST_BLOCK_ID,
                "state_timestamp": 1_700_000_001_u64,
            })),
        )
            .into_response(),
        // Test case: not found from a BK of an earlier release - plain-text 404
        (TEST_PLAIN_404_ACCOUNT_ID, _, Some("Bearer secret")) => {
            (StatusCode::NOT_FOUND, "not found").into_response()
        }
        // Test case: invalid response - return 500
        (
            "5555555555555555555555555555555555555555555555555555555555555555",
            _,
            Some("Bearer secret"),
        ) => (StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error").into_response(),
        // Test case: invalid shape - return 200 with unexpected JSON
        (TEST_BAD_JSON_ACCOUNT_ID, _, Some("Bearer secret")) => {
            Json(json!({ "unexpected": true })).into_response()
        }
        // Test case: invalid json - return 200 with plain text
        (TEST_NOT_JSON_ACCOUNT_ID, _, Some("Bearer secret")) => {
            (StatusCode::OK, "not-json").into_response()
        }
        (_, _, Some("Bearer secret")) => (StatusCode::NOT_FOUND, "not found").into_response(),
        (_, _, _) => (StatusCode::UNAUTHORIZED, "Unauthorized").into_response(),
    }
}

fn info_response(state: &MockState) -> Value {
    json!({
        "data": {
            "info": {
                "version": state.version,
                "time": 1_700_000_000_000_i64,
                "latency": 1,
                "rempEnabled": false
            }
        }
    })
}
