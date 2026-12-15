// 2022-2026 (c) Copyright Contributors to the GOSH DAO. All rights reserved.
//

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use serde_json::json;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use crate::ClientConfig;
use crate::ClientContext;
use crate::account;
use crate::account::ParamsOfGetAccount;
use crate::error::ClientError;
use crate::error::ClientResult;
use crate::net::ErrorCode;
use crate::net::NetworkConfig;

const ACC_HEX: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const DAPP_HEX: &str = "2222222222222222222222222222222222222222222222222222222222222222";

/// v3 server. `with_graphql` controls whether it exposes a `/graphql`
/// endpoint; `complete` controls whether the account response carries
/// `account_id` / `dapp_id`. The `/v2/account` handler accepts only the v3
/// query form and 400s anything else.
async fn mock_v3_server(
    port: u16,
    with_graphql: bool,
    complete: bool,
) -> (JoinHandle<()>, Arc<AtomicUsize>) {
    let graphql_hits = Arc::new(AtomicUsize::new(0));
    let hits = graphql_hits.clone();
    let mut app = Router::new().route(
        "/v2/account",
        get(move |Query(q): Query<HashMap<String, String>>| async move {
            if !q.contains_key("account_id") || !q.contains_key("dapp_id") {
                return (StatusCode::BAD_REQUEST, "legacy form rejected").into_response();
            }
            let mut body = json!({ "boc": "te6ccAAS", "state_timestamp": 1_700_000_001_i64 });
            if complete {
                body["account_id"] = json!(ACC_HEX);
                body["dapp_id"] = json!(DAPP_HEX);
            }
            Json(body).into_response()
        }),
    );
    if with_graphql {
        app = app.route(
            "/graphql",
            get(move || {
                let hits = hits.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({"data": {"info": {
                        "version": "0.9.0", "time": 1_700_000_000_i64,
                        "latency": 1_i64, "rempEnabled": false
                    }}}))
                }
            }),
        );
    }
    (spawn_server(port, app).await, graphql_hits)
}

async fn mock_recording_graphql_server(port: u16) -> (JoinHandle<()>, Arc<Mutex<Option<String>>>) {
    let captured: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let captured_handle = captured.clone();
    let app = Router::new().route(
        "/graphql",
        get(move |uri: axum::http::Uri| {
            let captured = captured_handle.clone();
            async move {
                *captured.lock().await = Some(uri.query().unwrap_or_default().to_string());
                Json(json!({"data": {"info": {
                    "time": 1_700_000_000_i64, "latency": 1_i64, "rempEnabled": false
                }}}))
            }
        }),
    );
    (spawn_server(port, app).await, captured)
}

async fn spawn_server(port: u16, app: Router) -> JoinHandle<()> {
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await.unwrap();
    let handle = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_secs(1)).await;
    handle
}

fn make_client(port: u16) -> Arc<ClientContext> {
    let config = ClientConfig {
        network: NetworkConfig {
            endpoints: Some(vec![format!("http://127.0.0.1:{port}")]),
            api_token: Some("secret".to_string()),
            ..Default::default()
        },
        ..Default::default()
    };
    Arc::new(ClientContext::new(config).unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_account_uses_v3_form_and_never_probes_graphql() -> ClientResult<()> {
    // The mock reports 0.9.0 and is ignored: version no longer selects a form,
    // and get_account must not call /graphql at all.
    let (handle, graphql_hits) = mock_v3_server(18611, true, true).await;
    let account = account::get_account(
        make_client(18611),
        ParamsOfGetAccount { account_id: ACC_HEX.to_owned(), dapp_id: DAPP_HEX.to_owned() },
    )
    .await?;
    assert_eq!(account.boc, "te6ccAAS");
    assert_eq!(account.account_id, ACC_HEX);
    assert_eq!(account.dapp_id, DAPP_HEX);
    assert_eq!(graphql_hits.load(Ordering::SeqCst), 0, "get_account must not probe GraphQL");
    handle.abort();
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_account_works_without_graphql() -> ClientResult<()> {
    let (handle, _) = mock_v3_server(18612, false, true).await;
    let account = account::get_account(
        make_client(18612),
        ParamsOfGetAccount { account_id: ACC_HEX.to_owned(), dapp_id: DAPP_HEX.to_owned() },
    )
    .await?;
    assert_eq!(account.boc, "te6ccAAS");
    handle.abort();
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_account_fills_ids_when_server_omits_them() -> ClientResult<()> {
    // Deliberate fallback: values come from `params` rather than being
    // returned empty inside a successful result.
    let (handle, _) = mock_v3_server(18613, true, false).await;
    let account = account::get_account(
        make_client(18613),
        ParamsOfGetAccount { account_id: ACC_HEX.to_owned(), dapp_id: DAPP_HEX.to_owned() },
    )
    .await?;
    assert_eq!(account.account_id, ACC_HEX);
    assert_eq!(account.dapp_id, DAPP_HEX);
    assert_eq!(account.thread_id, None);
    assert_eq!(account.height, None);
    handle.abort();
    Ok(())
}

// Each test below serves one class of `/v2/account` answer, as BK and BM give
// it, and checks the error code and `data` the client gets.

const OTHER_DAPP_HEX: &str = "3333333333333333333333333333333333333333333333333333333333333333";
const THREAD_HEX: &str = "00000000000000000000000000000000000000000000000000000000000000000001";
const BLOCK_HEX: &str = "4444444444444444444444444444444444444444444444444444444444444444";

/// A server whose `/v2/account` gives every request the same answer. Returns
/// the server and a client pointed at it.
async fn serve_account_answer(
    status: StatusCode,
    content_type: &'static str,
    body: String,
) -> (JoinHandle<()>, Arc<ClientContext>) {
    let app = Router::new().route(
        "/v2/account",
        get(move || async move {
            (status, [(axum::http::header::CONTENT_TYPE, content_type)], body).into_response()
        }),
    );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (handle, make_client(port))
}

async fn get_account_error(status: StatusCode, body: serde_json::Value) -> ClientError {
    get_account_error_raw(status, "application/json", body.to_string()).await
}

async fn get_account_error_raw(
    status: StatusCode,
    content_type: &'static str,
    body: String,
) -> ClientError {
    let (handle, client) = serve_account_answer(status, content_type, body).await;
    let result = account::get_account(
        client,
        ParamsOfGetAccount { account_id: ACC_HEX.to_owned(), dapp_id: DAPP_HEX.to_owned() },
    )
    .await;
    handle.abort();
    match result {
        Ok(account) => panic!("expected an error, got {account:?}"),
        Err(err) => err,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_account_maps_account_not_found() {
    // After a redirect BK reports the dApp it looked in, not the requested one.
    let body = json!({
        "code": "account_not_found",
        "message": "Account not found in the finalized state",
        "account_id": ACC_HEX,
        "dapp_id": OTHER_DAPP_HEX,
        "thread_id": THREAD_HEX,
        "height": 42,
        "block_id": BLOCK_HEX,
        "state_timestamp": 1_700_000_002_u64,
    });
    let err = get_account_error(StatusCode::NOT_FOUND, body.clone()).await;

    assert_eq!(err.code(), ErrorCode::AccountNotFound as u32, "got: {err}");
    let data = err.data();
    assert_eq!(data["account_id"], ACC_HEX);
    assert_eq!(data["dapp_id"], OTHER_DAPP_HEX);
    assert_eq!(data["thread_id"], THREAD_HEX);
    assert_eq!(data["height"], 42);
    assert_eq!(data["block_id"], BLOCK_HEX);
    assert_eq!(data["state_timestamp"], 1_700_000_002_u64);
    assert_eq!(data["http_status"], 404);
    assert_eq!(data["response_body"], body);
    for part in [ACC_HEX, OTHER_DAPP_HEX, THREAD_HEX, "height 42"] {
        assert!(err.message().contains(part), "message lacks {part}: {}", err.message());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_account_not_found_skips_body_fields_of_a_wrong_type() {
    // No ids, a `null` thread and a text height: the ids come from the
    // request, the other two are left out instead of handed on as they are.
    let body = json!({
        "code": "account_not_found",
        "thread_id": null,
        "height": "42",
        "block_id": "",
    });
    let err = get_account_error(StatusCode::NOT_FOUND, body).await;

    assert_eq!(err.code(), ErrorCode::AccountNotFound as u32, "got: {err}");
    let data = err.data();
    assert_eq!(data["account_id"], ACC_HEX);
    assert_eq!(data["dapp_id"], DAPP_HEX);
    for absent in ["thread_id", "height", "block_id", "state_timestamp"] {
        assert!(data.get(absent).is_none(), "{absent} must be left out: {data}");
    }
    // Only the quoted body may show them, not the fields the message names.
    assert!(!err.message().contains("thread_id null"), "got: {}", err.message());
    assert!(!err.message().contains("height \"42\""), "got: {}", err.message());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_account_maps_state_unavailable() {
    let body = json!({
        "code": "state_unavailable",
        "message": "No finalized state of the thread",
        "account_id": ACC_HEX,
        "dapp_id": DAPP_HEX,
        "thread_id": THREAD_HEX,
    });
    let err = get_account_error(StatusCode::SERVICE_UNAVAILABLE, body.clone()).await;

    assert_eq!(err.code(), ErrorCode::StateUnavailable as u32, "got: {err}");
    let data = err.data();
    assert_eq!(data["thread_id"], THREAD_HEX);
    assert_eq!(data["account_id"], ACC_HEX);
    assert_eq!(data["dapp_id"], DAPP_HEX);
    assert_eq!(data["http_status"], 503);
    assert_eq!(data["response_body"], body);
    assert!(data.get("height").is_none(), "no height in a 503: {data}");
    assert!(err.message().contains("retry later"), "got: {}", err.message());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_account_maps_bk_unavailable_to_state_unavailable() {
    // block-manager, when no BK answered with anything but 5xx.
    let body = json!({
        "code": "bk_unavailable",
        "message": "All BK API endpoints failed",
        "account_id": ACC_HEX,
        "dapp_id": DAPP_HEX,
    });
    let err = get_account_error(StatusCode::SERVICE_UNAVAILABLE, body).await;

    assert_eq!(err.code(), ErrorCode::StateUnavailable as u32, "got: {err}");
    assert!(err.data().get("thread_id").is_none());
    assert!(err.message().contains("All BK API endpoints failed"), "got: {}", err.message());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_account_maps_unavailable_code_on_any_status() {
    for (status, code) in [
        (StatusCode::BAD_GATEWAY, "bk_unavailable"),
        (StatusCode::INTERNAL_SERVER_ERROR, "state_unavailable"),
    ] {
        let err = get_account_error(status, json!({ "code": code })).await;
        assert_eq!(err.code(), ErrorCode::StateUnavailable as u32, "{status} {code}: {err}");
        assert_eq!(err.data()["http_status"], status.as_u16());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_account_maps_any_503_to_state_unavailable() {
    // A proxy in front of block-manager answers 503 in text.
    let err = get_account_error_raw(
        StatusCode::SERVICE_UNAVAILABLE,
        "text/plain",
        "Service Temporarily Unavailable".to_owned(),
    )
    .await;

    assert_eq!(err.code(), ErrorCode::StateUnavailable as u32, "got: {err}");
    // No `message` in a text body: the body itself is quoted.
    assert!(err.message().contains("Service Temporarily Unavailable"), "got: {}", err.message());
    let data = err.data();
    assert_eq!(data["response_body"], "Service Temporarily Unavailable");
    // Nothing in the body to take them from: the request's own.
    assert_eq!(data["account_id"], ACC_HEX);
    assert_eq!(data["dapp_id"], DAPP_HEX);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_account_keeps_unmarked_404_as_not_found() {
    // A wrong route, a proxy, or a BK of an earlier release: no
    // `account_not_found` marker. The body is quoted in the message.
    let err =
        get_account_error_raw(StatusCode::NOT_FOUND, "text/plain", "404 page not found".to_owned())
            .await;
    assert_eq!(err.code(), ErrorCode::NotFound as u32, "got: {err}");
    assert!(err.message().contains("404 page not found"), "got: {}", err.message());
    assert_eq!(err.data()["http_status"], 404);
    assert_eq!(err.data()["response_body"], "404 page not found");
    assert!(err.data().get("thread_id").is_none());

    let body = json!({ "code": "no_route", "message": "no such route" });
    let err = get_account_error(StatusCode::NOT_FOUND, body.clone()).await;
    assert_eq!(err.code(), ErrorCode::NotFound as u32, "got: {err}");
    assert_eq!(err.data()["response_body"], body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_account_keeps_other_statuses_as_invalid_server_response() {
    let body = json!({ "code": "internal", "message": "storage failure" });
    let err = get_account_error(StatusCode::INTERNAL_SERVER_ERROR, body.clone()).await;
    assert_eq!(err.code(), ErrorCode::InvalidServerResponse as u32, "got: {err}");
    assert_eq!(err.data()["http_status"], 500);
    assert_eq!(err.data()["response_body"], body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_account_keeps_unauthorized_whatever_the_body() {
    let err =
        get_account_error(StatusCode::UNAUTHORIZED, json!({ "code": "bk_unavailable" })).await;
    assert_eq!(err.code(), ErrorCode::Unauthorized as u32, "got: {err}");
    assert_eq!(err.data()["http_status"], 401);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_account_rejects_200_with_empty_boc() {
    let body = json!({ "boc": "", "account_id": ACC_HEX, "dapp_id": DAPP_HEX });
    let (handle, client) =
        serve_account_answer(StatusCode::OK, "application/json", body.to_string()).await;
    let err = account::get_account(
        client,
        ParamsOfGetAccount { account_id: ACC_HEX.to_owned(), dapp_id: DAPP_HEX.to_owned() },
    )
    .await
    .expect_err("an empty boc is not an account");
    handle.abort();
    assert_eq!(err.code(), ErrorCode::InvalidServerResponse as u32, "got: {err}");
    assert!(err.message().contains("boc"), "got: {}", err.message());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_account_returns_thread_id_and_height() -> ClientResult<()> {
    let body = json!({
        "boc": "te6ccAAS",
        "account_id": ACC_HEX,
        "dapp_id": DAPP_HEX,
        "state_timestamp": 1_700_000_001_u64,
        "thread_id": THREAD_HEX,
        "height": 42,
    });
    let (handle, client) =
        serve_account_answer(StatusCode::OK, "application/json", body.to_string()).await;
    let account = account::get_account(
        client,
        ParamsOfGetAccount { account_id: ACC_HEX.to_owned(), dapp_id: DAPP_HEX.to_owned() },
    )
    .await?;
    handle.abort();
    assert_eq!(account.thread_id.as_deref(), Some(THREAD_HEX));
    assert_eq!(account.height, Some(42));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_account_rejects_empty_dapp_id() {
    let (handle, _) = mock_v3_server(18614, true, true).await;
    let err = account::get_account(
        make_client(18614),
        ParamsOfGetAccount { account_id: ACC_HEX.to_owned(), dapp_id: String::new() },
    )
    .await
    .expect_err("empty dapp_id must be refused");
    // Deliberately NOT DappIdRequired (518): that code is raised only on the
    // send path, which has an explicit is_empty() check. `get_account` has
    // none and reaches `validate_hex_id`, so an empty value is refused the
    // same way a malformed one is -- InvalidData (512). Pinning the code
    // keeps the two paths from being conflated again.
    assert_eq!(
        err.code(),
        crate::processing::ErrorCode::InvalidData as u32,
        "expected InvalidData, got: {err}"
    );
    assert!(err.message().contains("dapp_id"), "unexpected error: {}", err.message());
    handle.abort();
}

#[tokio::test]
async fn get_account_rejects_account_id_with_workchain() {
    let client = make_client(18616);
    let params = ParamsOfGetAccount {
        account_id: format!("0:{}", &ACC_HEX[..62]), // contains ':'
        dapp_id: DAPP_HEX.to_string(),
    };
    let err = account::get_account(client, params).await.unwrap_err();
    assert!(err.message().contains("account_id"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn endpoint_probe_does_not_request_version() -> ClientResult<()> {
    let (handle, captured_query) = mock_recording_graphql_server(18618).await;
    let client = make_client(18618);
    // `?`, not `let _ =`: resolution succeeding on a response without
    // `version` is half of what this test asserts.
    client.get_server_link()?.state().get_query_endpoint().await?;
    let q = captured_query.lock().await.clone().expect("graphql query captured");
    assert!(!q.contains("version"), "probe must not request version: {q}");
    handle.abort();
    Ok(())
}
