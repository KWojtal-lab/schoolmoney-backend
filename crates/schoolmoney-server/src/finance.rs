use crate::access::AuthUser;
use crate::{APIState, db_error, error, forbidden};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use schoolmoney_db::structs::{DBAccount, DBTransfer, DBWalletEntry};
use schoolmoney_db::{DatabaseConnection, Money, account_kind};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub fn account() -> axum::Router<APIState> {
    axum::Router::new()
        .route("/", get(list_accounts))
        .route("/transfer", post(transfer))
        .route("/deposit", post(deposit))
        .route("/history", get(wallet_history))
        .route("/{iban}", get(account_details))
        .route("/{iban}/transfers", get(list_transfers))
}


#[utoipa::path(
    get,
    path = "/account",
    tag = "Rachunki",
    summary = "Lista rachunków",
    description = "Zwraca konta osobiste użytkownika oraz konta zbiórek, których jest autorem. \
        Administrator widzi wszystkie konta.",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Lista rachunków", body = Vec<DBAccount>),
        (status = 401, description = "Brak lub niepoprawny token", body = String)
    )
)]
pub(crate) async fn list_accounts(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
) -> Response {
    match state.database.list_user_accounts(user.id).await {
        Ok(accounts) => Json(accounts).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/account/history",
    tag = "Rachunki",
    summary = "Historia portfela",
    description = "Zwraca historię operacji na koncie osobistym zalogowanego użytkownika \
        (wpłaty z zewnątrz, przelewy, wpłaty na zbiórki, wypłaty i zwroty), \
        wzbogaconą o dane drugiej strony i tytuł zbiórki.",
    security(("bearer_auth" = [])),
    params(
        ("limit" = Option<i64>, Query, description = "Maksymalna liczba operacji (1–200, domyślnie 50)")
    ),
    responses(
        (status = 200, description = "Historia portfela", body = WalletHistory),
        (status = 401, description = "Brak lub niepoprawny token", body = String),
        (status = 404, description = "Użytkownik nie ma konta osobistego", body = String)
    )
)]
pub(crate) async fn wallet_history(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Query(params): Query<LimitQuery>,
) -> Response {
    let account = match state.database.personal_account(user.id).await {
        Ok(account) => account,
        Err(err) => return db_error(err),
    };

    let limit = params.limit.unwrap_or(50).clamp(1, 200);
    match state.database.wallet_history(account.id, limit).await {
        Ok(entries) => Json(WalletHistory { account, entries }).into_response(),
        Err(err) => db_error(err),
    }
}


async fn can_access_account(
    database: &DatabaseConnection,
    user_id: i64,
    is_admin: bool,
    account: &DBAccount,
) -> Result<bool, Response> {
    if is_admin || account.owner_id == Some(user_id) {
        return Ok(true);
    }
    if account.kind == account_kind::COLLECTION {
        let author = database
            .fundraiser_author_of_account(account.id)
            .await
            .map_err(db_error)?;
        return Ok(author == Some(user_id));
    }
    Ok(false)
}


#[utoipa::path(
    get,
    path = "/account/{iban}",
    tag = "Rachunki",
    summary = "Szczegóły rachunku",
    description = "Zwraca dane konta oraz ostatnie 100 przelewów.",
    security(("bearer_auth" = [])),
    params(
        ("iban" = String, Path, description = "Numer IBAN rachunku")
    ),
    responses(
        (status = 200, description = "Szczegóły rachunku", body = AccountDetails),
        (status = 403, description = "Brak dostępu do rachunku", body = String),
        (status = 404, description = "Nie znaleziono rachunku", body = String)
    )
)]
pub(crate) async fn account_details(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(iban): Path<String>,
) -> Response {
    let account = match state.database.get_account_by_iban(&iban).await {
        Ok(account) => account,
        Err(err) => return db_error(err),
    };

    match can_access_account(&state.database, user.id, user.is_admin(), &account).await {
        Ok(true) => {}
        Ok(false) => return forbidden(),
        Err(response) => return response,
    }

    let transfers = match state.database.list_transfers(account.id, 100).await {
        Ok(transfers) => transfers,
        Err(err) => return db_error(err),
    };

    Json(AccountDetails { account, transfers }).into_response()
}


#[utoipa::path(
    get,
    path = "/account/{iban}/transfers",
    tag = "Rachunki",
    summary = "Historia przelewów",
    description = "Zwraca przelewy rachunku, od najnowszych. Limit domyślnie 50.",
    security(("bearer_auth" = [])),
    params(
        ("iban" = String, Path, description = "Numer IBAN rachunku"),
        ("limit" = Option<i64>, Query, description = "Maksymalna liczba przelewów (1–200)")
    ),
    responses(
        (status = 200, description = "Lista przelewów", body = Vec<DBTransfer>),
        (status = 403, description = "Brak dostępu do rachunku", body = String),
        (status = 404, description = "Nie znaleziono rachunku", body = String)
    )
)]
pub(crate) async fn list_transfers(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(iban): Path<String>,
    Query(params): Query<LimitQuery>,
) -> Response {
    let account = match state.database.get_account_by_iban(&iban).await {
        Ok(account) => account,
        Err(err) => return db_error(err),
    };

    match can_access_account(&state.database, user.id, user.is_admin(), &account).await {
        Ok(true) => {}
        Ok(false) => return forbidden(),
        Err(response) => return response,
    }

    let limit = params.limit.unwrap_or(50).clamp(1, 200);
    match state.database.list_transfers(account.id, limit).await {
        Ok(transfers) => Json(transfers).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/account/transfer",
    tag = "Rachunki",
    summary = "Przelew między rachunkami",
    description = "Wykonuje przelew między kontami. Brak `to_iban` oznacza wypłatę poza system \
        (na domyślne konto zewnętrzne).",
    security(("bearer_auth" = [])),
    request_body = TransferRequest,
    responses(
        (status = 201, description = "Przelew został wykonany", body = TransferResponse),
        (status = 400, description = "Niepoprawna kwota, tytuł lub to samo konto", body = String),
        (status = 403, description = "Brak dostępu do rachunku źródłowego", body = String),
        (status = 404, description = "Nie znaleziono rachunku", body = String)
    )
)]
pub(crate) async fn transfer(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Json(params): Json<TransferRequest>,
) -> Response {
    if params.amount <= 0 {
        return error(StatusCode::BAD_REQUEST, "Kwota musi być dodatnia");
    }
    if params.title.trim().len() < 2 {
        return error(StatusCode::BAD_REQUEST, "Podaj tytuł przelewu");
    }

    let from = match state.database.get_account_by_iban(&params.from_iban).await {
        Ok(account) => account,
        Err(err) => return db_error(err),
    };
    match can_access_account(&state.database, user.id, user.is_admin(), &from).await {
        Ok(true) => {}
        Ok(false) => return forbidden(),
        Err(response) => return response,
    }

    
    let to = match params.to_iban {
        Some(iban) if !iban.trim().is_empty() => {
            match state.database.get_account_by_iban(iban.trim()).await {
                Ok(account) => account,
                Err(err) => return db_error(err),
            }
        }
        _ => match state.database.default_external_account().await {
            Ok(account) => account,
            Err(err) => return db_error(err),
        },
    };

    if from.id == to.id {
        return error(
            StatusCode::BAD_REQUEST,
            "Konto źródłowe i docelowe są takie same",
        );
    }

    match state
        .database
        .transfer(from.id, to.id, params.amount, params.title.trim())
        .await
    {
        Ok(transfer_id) => (
            StatusCode::CREATED,
            Json(TransferResponse {
                transfer_id,
                from_iban: from.iban,
                to_iban: to.iban,
                amount: params.amount,
            }),
        )
            .into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/account/deposit",
    tag = "Rachunki",
    summary = "Wpłata na konto osobiste",
    description = "Symulowana wpłata z rachunku zewnętrznego, uzupełniająca saldo konta osobistego.",
    security(("bearer_auth" = [])),
    request_body = DepositRequest,
    responses(
        (status = 201, description = "Wpłata została zaksięgowana", body = TransferResponse),
        (status = 400, description = "Niepoprawna kwota", body = String),
        (status = 401, description = "Brak lub niepoprawny token", body = String)
    )
)]
pub(crate) async fn deposit(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Json(params): Json<DepositRequest>,
) -> Response {
    if params.amount <= 0 {
        return error(StatusCode::BAD_REQUEST, "Kwota musi być dodatnia");
    }

    let personal = match state.database.personal_account(user.id).await {
        Ok(account) => account,
        Err(err) => return db_error(err),
    };
    let external = match state.database.default_external_account().await {
        Ok(account) => account,
        Err(err) => return db_error(err),
    };

    let title = params
        .title
        .unwrap_or_else(|| "Wpłata z rachunku zewnętrznego".to_string());

    match state
        .database
        .transfer(external.id, personal.id, params.amount, &title)
        .await
    {
        Ok(transfer_id) => (
            StatusCode::CREATED,
            Json(TransferResponse {
                transfer_id,
                from_iban: external.iban,
                to_iban: personal.iban,
                amount: params.amount,
            }),
        )
            .into_response(),
        Err(err) => db_error(err),
    }
}


#[derive(Serialize, ToSchema)]
pub(crate) struct AccountDetails {
    
    pub account: DBAccount,
    
    pub transfers: Vec<DBTransfer>,
}


#[derive(Serialize, ToSchema)]
pub(crate) struct WalletHistory {
    
    pub account: DBAccount,
    
    pub entries: Vec<DBWalletEntry>,
}


#[derive(Serialize, ToSchema)]
pub(crate) struct TransferResponse {
    
    pub transfer_id: i64,
    
    pub from_iban: String,
    
    pub to_iban: String,
    
    pub amount: Money,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct TransferRequest {
    
    pub from_iban: String,
    
    #[serde(default)]
    pub to_iban: Option<String>,
    
    pub amount: Money,
    
    pub title: String,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct DepositRequest {
    
    pub amount: Money,
    
    #[serde(default)]
    pub title: Option<String>,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct LimitQuery {
    
    #[serde(default)]
    pub limit: Option<i64>,
}
