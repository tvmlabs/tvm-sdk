# Module account

Provides information about account.


## Functions
[get_account](mod\_account.md#get_account) – Returns the account state from the REST API (`GET /v2/account`).

## Types
[AccountErrorCode](mod\_account.md#accounterrorcode)

[ParamsOfGetAccount](mod\_account.md#paramsofgetaccount)

[ResultOfGetAccount](mod\_account.md#resultofgetaccount)


# Functions
## get_account

Returns the account state from the REST API (`GET /v2/account`).

Errors that tell what happened to the account:

- `AccountNotFound` (624): the finalized state of the account's thread has
  no such account. `data` holds `account_id`, `dapp_id`, `thread_id`,
  `height`, `block_id` and `state_timestamp` of that state, as far as the
  server reports them.
- `StateUnavailable` (625): a 503, or a `code` of `state_unavailable` or
  `bk_unavailable` on any status but 401. The server has no state to read
  the account from right now. Retry later, with a bound on attempts:
  block-manager also answers 503 when every BK fails for good.
  `data.thread_id` names the thread when the server reports it.
- `NotFound` (622): a 404 that does not say `account_not_found`, from a
  wrong route, a proxy or a server of an earlier release.
- `Unauthorized` (615): a 401, whatever its body.
- `InvalidServerResponse` (605): any other status, or a 200 response with a
  missing or empty `boc`. A 200 response that is not JSON gives the client
  error `HttpRequestParseError` (12).

Every error for a status other than 200 carries `data.http_status` and
`data.response_body`: the body as a JSON object or array, or as text
otherwise.

```ts
type ParamsOfGetAccount = {
    account_id: string,
    dapp_id: string
}

type ResultOfGetAccount = {
    boc: string,
    dapp_id: string,
    state_timestamp?: bigint,
    account_id: string,
    thread_id?: string,
    height?: bigint
}

function get_account(
    params: ParamsOfGetAccount,
): Promise<ResultOfGetAccount>;

function get_account_sync(
    params: ParamsOfGetAccount,
): ResultOfGetAccount;
```
NOTE: Sync version is available only for `lib-node` binding.
### Parameters
- `account_id`: _string_ – Account ID as a 64-character hex string (no 0x, no workchain).
- `dapp_id`: _string_ – Dapp ID as a 64-character hex string (no 0x).
<br>Required.


### Result

- `boc`: _string_ – Account BOC, base64-encoded.
- `dapp_id`: _string_ – Dapp ID the account was read from.
<br>`params.dapp_id` when the server does not report it.
- `state_timestamp`?: _bigint_ – Timestamp of the finalized state the account was read from.
- `account_id`: _string_ – Account ID.
<br>`params.account_id` when the server does not report it.
- `thread_id`?: _string_ – Thread of the finalized state the account was read from, 68 hex characters.
<br>Absent when the server does not report it.
- `height`?: _bigint_ – Height of that state's block in `thread_id`.
<br>Absent when the server does not report it.


# Types
## AccountErrorCode
```ts
enum AccountErrorCode {
    NotImplemented = 1,
    InvalidHex = 2,
    InvalidBase64 = 3,
    InvalidAddress = 4,
    CallbackParamsCantBeConvertedToJson = 5,
    WebsocketConnectError = 6,
    WebsocketReceiveError = 7,
    WebsocketSendError = 8,
    HttpClientCreateError = 9,
    HttpRequestCreateError = 10,
    HttpRequestSendError = 11,
    HttpRequestParseError = 12,
    CallbackNotRegistered = 13,
    NetModuleNotInit = 14,
    InvalidConfig = 15,
    CannotCreateRuntime = 16,
    InvalidContextHandle = 17,
    CannotSerializeResult = 18,
    CannotSerializeError = 19,
    CannotConvertJsValueToJson = 20,
    CannotReceiveSpawnedResult = 21,
    SetTimerError = 22,
    InvalidParams = 23,
    ContractsAddressConversionFailed = 24,
    UnknownFunction = 25,
    AppRequestError = 26,
    NoSuchRequest = 27,
    CanNotSendRequestResult = 28,
    CanNotReceiveRequestResult = 29,
    CanNotParseRequestResult = 30,
    UnexpectedCallbackResponse = 31,
    CanNotParseNumber = 32,
    InternalError = 33,
    InvalidHandle = 34,
    LocalStorageError = 35,
    InvalidData = 36
}
```
One of the following value:

- `NotImplemented = 1`
- `InvalidHex = 2`
- `InvalidBase64 = 3`
- `InvalidAddress = 4`
- `CallbackParamsCantBeConvertedToJson = 5`
- `WebsocketConnectError = 6`
- `WebsocketReceiveError = 7`
- `WebsocketSendError = 8`
- `HttpClientCreateError = 9`
- `HttpRequestCreateError = 10`
- `HttpRequestSendError = 11`
- `HttpRequestParseError = 12`
- `CallbackNotRegistered = 13`
- `NetModuleNotInit = 14`
- `InvalidConfig = 15`
- `CannotCreateRuntime = 16`
- `InvalidContextHandle = 17`
- `CannotSerializeResult = 18`
- `CannotSerializeError = 19`
- `CannotConvertJsValueToJson = 20`
- `CannotReceiveSpawnedResult = 21`
- `SetTimerError = 22`
- `InvalidParams = 23`
- `ContractsAddressConversionFailed = 24`
- `UnknownFunction = 25`
- `AppRequestError = 26`
- `NoSuchRequest = 27`
- `CanNotSendRequestResult = 28`
- `CanNotReceiveRequestResult = 29`
- `CanNotParseRequestResult = 30`
- `UnexpectedCallbackResponse = 31`
- `CanNotParseNumber = 32`
- `InternalError = 33`
- `InvalidHandle = 34`
- `LocalStorageError = 35`
- `InvalidData = 36`


## ParamsOfGetAccount
```ts
type ParamsOfGetAccount = {
    account_id: string,
    dapp_id: string
}
```
- `account_id`: _string_ – Account ID as a 64-character hex string (no 0x, no workchain).
- `dapp_id`: _string_ – Dapp ID as a 64-character hex string (no 0x).
<br>Required.


## ResultOfGetAccount
```ts
type ResultOfGetAccount = {
    boc: string,
    dapp_id: string,
    state_timestamp?: bigint,
    account_id: string,
    thread_id?: string,
    height?: bigint
}
```
- `boc`: _string_ – Account BOC, base64-encoded.
- `dapp_id`: _string_ – Dapp ID the account was read from.
<br>`params.dapp_id` when the server does not report it.
- `state_timestamp`?: _bigint_ – Timestamp of the finalized state the account was read from.
- `account_id`: _string_ – Account ID.
<br>`params.account_id` when the server does not report it.
- `thread_id`?: _string_ – Thread of the finalized state the account was read from, 68 hex characters.
<br>Absent when the server does not report it.
- `height`?: _bigint_ – Height of that state's block in `thread_id`.
<br>Absent when the server does not report it.


