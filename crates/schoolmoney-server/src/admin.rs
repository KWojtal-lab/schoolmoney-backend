use crate::access::AdminUser;
use crate::{APIState, db_error, error};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use log::{info, warn};
use schoolmoney_db::structs::{DBAccount, DBClass, DBFundraiser, DBUser};
use schoolmoney_db::{DatabaseConnection, DbError, role};
use serde::Deserialize;
use utoipa::ToSchema;

const DEFAULT_ADMIN_EMAIL: &str = "admin@schoolmoney.local";
const DEFAULT_ADMIN_PASSWORD: &str = "admin123";

pub fn admin() -> axum::Router<APIState> {
    axum::Router::new()
        .route("/users", get(list_users))
        .route("/users/{id}/block", post(block_user))
        .route("/users/{id}/unblock", post(unblock_user))
        .route("/users/{id}/role", post(set_role))
        .route("/treasurers", get(list_treasurers))
        .route("/classes", get(list_classes))
        .route("/classes/{id}/block", post(block_class))
        .route("/classes/{id}/unblock", post(unblock_class))
        .route("/fundraisers", get(list_fundraisers))
        .route("/fundraisers/{id}/block", post(block_fundraiser))
        .route("/fundraisers/{id}/unblock", post(unblock_fundraiser))
        .route(
            "/external-accounts",
            get(list_external).post(create_external),
        )
        .route("/report", get(system_report))
}


pub async fn ensure_defaults(database: &DatabaseConnection) {
    let email = std::env::var("ADMIN_EMAIL").unwrap_or_else(|_| DEFAULT_ADMIN_EMAIL.to_string());

    match database.get_user_by_email(&email).await {
        Ok(_) => {}
        Err(DbError::NotFound) => {
            let password = std::env::var("ADMIN_PASSWORD")
                .unwrap_or_else(|_| DEFAULT_ADMIN_PASSWORD.to_string());
            match DBUser::insert_new(
                "Administrator",
                "Systemu",
                &email,
                0,
                &password,
                role::ADMIN,
                database,
            )
            .await
            {
                Ok(_) => info!("Utworzono konto administratora: {email}"),
                Err(err) => warn!("Nie udało się utworzyć konta administratora: {err:?}"),
            }
        }
        Err(err) => warn!("Błąd podczas sprawdzania konta administratora: {err:?}"),
    }

    if database.default_external_account().await.is_err()
        && let Err(err) = database
            .create_external_account("Rachunek zewnętrzny")
            .await
    {
        warn!("Nie udało się utworzyć rachunku zewnętrznego: {err:?}");
    }
}


#[utoipa::path(
    get,
    path = "/admin/users",
    tag = "Administracja",
    summary = "Lista użytkowników",
    description = "Zwraca użytkowników z opcjonalnym filtrem roli i wyszukiwaniem po nazwisku/emailu.",
    security(("bearer_auth" = [])),
    params(
        ("role" = Option<String>, Query, description = "Filtr roli: parent, child, treasurer, admin"),
        ("q" = Option<String>, Query, description = "Fraza wyszukiwania"),
        ("limit" = Option<i64>, Query, description = "Limit wyników (1–500)"),
        ("offset" = Option<i64>, Query, description = "Przesunięcie wyników")
    ),
    responses(
        (status = 200, description = "Lista użytkowników", body = Vec<DBUser>),
        (status = 401, description = "Brak lub niepoprawny token", body = String),
        (status = 403, description = "Brak uprawnień administratora", body = String)
    )
)]
pub(crate) async fn list_users(
    State(state): State<APIState>,
    _admin: AdminUser,
    Query(params): Query<UsersQuery>,
) -> Response {
    let limit = params.limit.unwrap_or(100).clamp(1, 500);
    let offset = params.offset.unwrap_or(0).max(0);

    match state
        .database
        .list_users(params.role.as_deref(), params.q.as_deref(), limit, offset)
        .await
    {
        Ok(users) => Json(users).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/admin/treasurers",
    tag = "Administracja",
    summary = "Lista Skarbników",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Lista użytkowników z rolą Skarbnika", body = Vec<DBUser>),
        (status = 403, description = "Brak uprawnień administratora", body = String)
    )
)]
pub(crate) async fn list_treasurers(State(state): State<APIState>, _admin: AdminUser) -> Response {
    match state
        .database
        .list_users(Some(role::TREASURER), None, 500, 0)
        .await
    {
        Ok(users) => Json(users).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/admin/users/{id}/block",
    tag = "Administracja",
    summary = "Blokada użytkownika",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator użytkownika")
    ),
    responses(
        (status = 204, description = "Użytkownik został zablokowany"),
        (status = 400, description = "Próba zablokowania własnego konta", body = String),
        (status = 403, description = "Brak uprawnień administratora", body = String),
        (status = 404, description = "Nie znaleziono użytkownika", body = String)
    )
)]
pub(crate) async fn block_user(
    State(state): State<APIState>,
    admin: AdminUser,
    Path(id): Path<i64>,
) -> Response {
    set_blocked(&state, &admin, id, true).await
}


#[utoipa::path(
    post,
    path = "/admin/users/{id}/unblock",
    tag = "Administracja",
    summary = "Odblokowanie użytkownika",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator użytkownika")
    ),
    responses(
        (status = 204, description = "Użytkownik został odblokowany"),
        (status = 400, description = "Próba odblokowania własnego konta", body = String),
        (status = 403, description = "Brak uprawnień administratora", body = String),
        (status = 404, description = "Nie znaleziono użytkownika", body = String)
    )
)]
pub(crate) async fn unblock_user(
    State(state): State<APIState>,
    admin: AdminUser,
    Path(id): Path<i64>,
) -> Response {
    set_blocked(&state, &admin, id, false).await
}

async fn set_blocked(state: &APIState, admin: &AdminUser, id: i64, blocked: bool) -> Response {
    if admin.0.id == id {
        return error(
            StatusCode::BAD_REQUEST,
            "Nie można zablokować własnego konta",
        );
    }
    match state.database.set_user_blocked(id, blocked).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/admin/users/{id}/role",
    tag = "Administracja",
    summary = "Zmiana roli użytkownika",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator użytkownika")
    ),
    request_body = SetRole,
    responses(
        (status = 204, description = "Rola została zmieniona"),
        (status = 400, description = "Nieznana rola", body = String),
        (status = 403, description = "Brak uprawnień administratora", body = String),
        (status = 404, description = "Nie znaleziono użytkownika", body = String)
    )
)]
pub(crate) async fn set_role(
    State(state): State<APIState>,
    _admin: AdminUser,
    Path(id): Path<i64>,
    Json(params): Json<SetRole>,
) -> Response {
    let allowed = [role::PARENT, role::CHILD, role::TREASURER, role::ADMIN];
    if !allowed.contains(&params.role.as_str()) {
        return error(StatusCode::BAD_REQUEST, "Nieznana rola");
    }
    match state.database.set_user_role(id, &params.role).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/admin/classes",
    tag = "Administracja",
    summary = "Lista wszystkich klas",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Lista klas", body = Vec<DBClass>),
        (status = 403, description = "Brak uprawnień administratora", body = String)
    )
)]
pub(crate) async fn list_classes(State(state): State<APIState>, _admin: AdminUser) -> Response {
    match state.database.list_all_classes().await {
        Ok(classes) => Json(classes).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/admin/classes/{id}/block",
    tag = "Administracja",
    summary = "Blokada klasy",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy")
    ),
    responses(
        (status = 204, description = "Klasa została zablokowana"),
        (status = 403, description = "Brak uprawnień administratora", body = String),
        (status = 404, description = "Nie znaleziono klasy", body = String)
    )
)]
pub(crate) async fn block_class(
    State(state): State<APIState>,
    _admin: AdminUser,
    Path(id): Path<i64>,
) -> Response {
    match state.database.set_class_blocked(id, true).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/admin/classes/{id}/unblock",
    tag = "Administracja",
    summary = "Odblokowanie klasy",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy")
    ),
    responses(
        (status = 204, description = "Klasa została odblokowana"),
        (status = 403, description = "Brak uprawnień administratora", body = String),
        (status = 404, description = "Nie znaleziono klasy", body = String)
    )
)]
pub(crate) async fn unblock_class(
    State(state): State<APIState>,
    _admin: AdminUser,
    Path(id): Path<i64>,
) -> Response {
    match state.database.set_class_blocked(id, false).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/admin/fundraisers",
    tag = "Administracja",
    summary = "Lista wszystkich zbiórek",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Lista zbiórek", body = Vec<DBFundraiser>),
        (status = 403, description = "Brak uprawnień administratora", body = String)
    )
)]
pub(crate) async fn list_fundraisers(State(state): State<APIState>, _admin: AdminUser) -> Response {
    match state.database.list_all_fundraisers().await {
        Ok(fundraisers) => Json(fundraisers).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/admin/fundraisers/{id}/block",
    tag = "Administracja",
    summary = "Blokada zbiórki",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki")
    ),
    responses(
        (status = 204, description = "Zbiórka została zablokowana"),
        (status = 403, description = "Brak uprawnień administratora", body = String),
        (status = 404, description = "Nie znaleziono zbiórki", body = String)
    )
)]
pub(crate) async fn block_fundraiser(
    State(state): State<APIState>,
    _admin: AdminUser,
    Path(id): Path<i64>,
) -> Response {
    match state.database.set_fundraiser_blocked(id, true).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/admin/fundraisers/{id}/unblock",
    tag = "Administracja",
    summary = "Odblokowanie zbiórki",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki")
    ),
    responses(
        (status = 204, description = "Zbiórka została odblokowana"),
        (status = 403, description = "Brak uprawnień administratora", body = String),
        (status = 404, description = "Nie znaleziono zbiórki", body = String)
    )
)]
pub(crate) async fn unblock_fundraiser(
    State(state): State<APIState>,
    _admin: AdminUser,
    Path(id): Path<i64>,
) -> Response {
    match state.database.set_fundraiser_blocked(id, false).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/admin/external-accounts",
    tag = "Administracja",
    summary = "Lista rachunków zewnętrznych",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Lista rachunków zewnętrznych", body = Vec<DBAccount>),
        (status = 403, description = "Brak uprawnień administratora", body = String)
    )
)]
pub(crate) async fn list_external(State(state): State<APIState>, _admin: AdminUser) -> Response {
    match state.database.list_external_accounts().await {
        Ok(accounts) => Json(accounts).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/admin/external-accounts",
    tag = "Administracja",
    summary = "Utworzenie rachunku zewnętrznego",
    security(("bearer_auth" = [])),
    request_body = NewExternalAccount,
    responses(
        (status = 201, description = "Rachunek został utworzony", body = DBAccount),
        (status = 400, description = "Niepoprawna nazwa rachunku", body = String),
        (status = 403, description = "Brak uprawnień administratora", body = String)
    )
)]
pub(crate) async fn create_external(
    State(state): State<APIState>,
    _admin: AdminUser,
    Json(params): Json<NewExternalAccount>,
) -> Response {
    if params.label.trim().len() < 2 {
        return error(StatusCode::BAD_REQUEST, "Niepoprawna nazwa rachunku");
    }
    match state
        .database
        .create_external_account(params.label.trim())
        .await
    {
        Ok(id) => match state.database.get_account(id).await {
            Ok(account) => (StatusCode::CREATED, Json(account)).into_response(),
            Err(err) => db_error(err),
        },
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/admin/report",
    tag = "Administracja",
    summary = "Raport systemu",
    description = "Zbiorczy raport finansowy wszystkich klas i zbiórek.",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Raport systemu", body = crate::report::SystemReport),
        (status = 403, description = "Brak uprawnień administratora", body = String)
    )
)]
pub(crate) async fn system_report(State(state): State<APIState>, _admin: AdminUser) -> Response {
    match crate::report::build_system_report(&state).await {
        Ok(report) => Json(report).into_response(),
        Err(response) => response,
    }
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct UsersQuery {
    
    #[serde(default)]
    pub role: Option<String>,
    
    #[serde(default)]
    pub q: Option<String>,
    
    #[serde(default)]
    pub limit: Option<i64>,
    
    #[serde(default)]
    pub offset: Option<i64>,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct SetRole {
    
    pub role: String,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct NewExternalAccount {
    
    pub label: String,
}
