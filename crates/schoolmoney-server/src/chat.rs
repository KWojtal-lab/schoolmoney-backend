use crate::access::{AuthUser, class_access};
use crate::{APIState, db_error, error};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Deserialize;
use utoipa::ToSchema;

pub fn chat() -> axum::Router<APIState> {
    axum::Router::new()
        .route("/class/{id}", get(class_messages).post(send_class_message))
        .route(
            "/direct/{user_id}",
            get(direct_messages).post(send_direct_message),
        )
        .route("/read", post(mark_read))
}


#[utoipa::path(
    get,
    path = "/chat/class/{id}",
    tag = "Czat",
    summary = "Historia czatu klasowego",
    description = "Zwraca wiadomości klasy, opcjonalnie tylko nowsze niż `after_id`. Limit domyślnie 100.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy"),
        ("after_id" = Option<i64>, Query, description = "Zwróć wiadomości o identyfikatorze większym niż podany"),
        ("limit" = Option<i64>, Query, description = "Maksymalna liczba wiadomości (1–200)")
    ),
    responses(
        (status = 200, description = "Lista wiadomości", body = Vec<schoolmoney_db::structs::DBChatMessage>),
        (status = 403, description = "Brak dostępu do klasy", body = String),
        (status = 404, description = "Nie znaleziono klasy", body = String)
    )
)]
pub(crate) async fn class_messages(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
    Query(params): Query<HistoryQuery>,
) -> Response {
    if let Err(response) = class_access(&state.database, &user, id).await {
        return response;
    }

    let limit = params.limit.unwrap_or(100).clamp(1, 200);
    match state
        .database
        .list_class_messages(id, params.after_id.unwrap_or(0), limit)
        .await
    {
        Ok(messages) => Json(messages).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/chat/class/{id}",
    tag = "Czat",
    summary = "Wysłanie wiadomości na czat klasowy",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy")
    ),
    request_body = MessageBody,
    responses(
        (status = 201, description = "Wiadomość została wysłana", body = schoolmoney_db::structs::DBChatMessage),
        (status = 400, description = "Pusta lub zbyt długa wiadomość", body = String),
        (status = 403, description = "Brak dostępu do klasy", body = String)
    )
)]
pub(crate) async fn send_class_message(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
    Json(params): Json<MessageBody>,
) -> Response {
    if let Err(response) = class_access(&state.database, &user, id).await {
        return response;
    }
    if params.body.trim().is_empty() {
        return error(StatusCode::BAD_REQUEST, "Wiadomość nie może być pusta");
    }
    if params.body.len() > 4000 {
        return error(StatusCode::BAD_REQUEST, "Wiadomość jest za długa");
    }

    match state
        .database
        .insert_chat_message(Some(id), user.id, None, params.body.trim())
        .await
    {
        Ok(message) => (StatusCode::CREATED, Json(message)).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/chat/direct/{user_id}",
    tag = "Czat",
    summary = "Historia wiadomości prywatnych",
    description = "Zwraca rozmowę z użytkownikiem i oznacza jego wiadomości jako przeczytane.",
    security(("bearer_auth" = [])),
    params(
        ("user_id" = i64, Path, description = "Identyfikator rozmówcy"),
        ("after_id" = Option<i64>, Query, description = "Zwróć wiadomości o identyfikatorze większym niż podany"),
        ("limit" = Option<i64>, Query, description = "Maksymalna liczba wiadomości (1–200)")
    ),
    responses(
        (status = 200, description = "Lista wiadomości", body = Vec<schoolmoney_db::structs::DBChatMessage>),
        (status = 400, description = "Rozmówca jest kontem dziecka", body = String),
        (status = 403, description = "Brak wspólnej klasy z rozmówcą", body = String)
    )
)]
pub(crate) async fn direct_messages(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(other_id): Path<i64>,
    Query(params): Query<HistoryQuery>,
) -> Response {
    match ensure_contact(&state, &user, user.id, other_id).await {
        Ok(()) => {}
        Err(response) => return response,
    }

    let limit = params.limit.unwrap_or(100).clamp(1, 200);
    let messages = match state
        .database
        .list_direct_messages(user.id, other_id, params.after_id.unwrap_or(0), limit)
        .await
    {
        Ok(messages) => messages,
        Err(err) => return db_error(err),
    };

    let _ = state
        .database
        .mark_direct_messages_read(user.id, Some(other_id))
        .await;

    Json(messages).into_response()
}


#[utoipa::path(
    post,
    path = "/chat/direct/{user_id}",
    tag = "Czat",
    summary = "Wysłanie wiadomości prywatnej",
    description = "Wymaga wspólnej klasy z rozmówcą (lub uprawnień administratora).",
    security(("bearer_auth" = [])),
    params(
        ("user_id" = i64, Path, description = "Identyfikator rozmówcy")
    ),
    request_body = MessageBody,
    responses(
        (status = 201, description = "Wiadomość została wysłana", body = schoolmoney_db::structs::DBChatMessage),
        (status = 400, description = "Pusta lub zbyt długa wiadomość", body = String),
        (status = 403, description = "Brak wspólnej klasy z rozmówcą", body = String)
    )
)]
pub(crate) async fn send_direct_message(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(other_id): Path<i64>,
    Json(params): Json<MessageBody>,
) -> Response {
    if params.body.trim().is_empty() {
        return error(StatusCode::BAD_REQUEST, "Wiadomość nie może być pusta");
    }
    if params.body.len() > 4000 {
        return error(StatusCode::BAD_REQUEST, "Wiadomość jest za długa");
    }
    match ensure_contact(&state, &user, user.id, other_id).await {
        Ok(()) => {}
        Err(response) => return response,
    }

    match state
        .database
        .insert_chat_message(None, user.id, Some(other_id), params.body.trim())
        .await
    {
        Ok(message) => (StatusCode::CREATED, Json(message)).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/chat/read",
    tag = "Czat",
    summary = "Oznaczenie wiadomości jako przeczytane",
    description = "Bez parametru `user_id` oznacza jako przeczytane wszystkie wiadomości prywatne.",
    security(("bearer_auth" = [])),
    request_body = ReadRequest,
    responses(
        (status = 204, description = "Wiadomości zostały oznaczone jako przeczytane"),
        (status = 401, description = "Brak lub niepoprawny token", body = String)
    )
)]
pub(crate) async fn mark_read(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Json(params): Json<ReadRequest>,
) -> Response {
    match state
        .database
        .mark_direct_messages_read(user.id, params.user_id)
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


async fn ensure_contact(
    state: &APIState,
    user: &schoolmoney_db::structs::DBUser,
    user_id: i64,
    other_id: i64,
) -> Result<(), Response> {
    if user.is_admin() {
        return Ok(());
    }

    let other = state.database.get_user(other_id).await.map_err(db_error)?;
    if !other.is_adult() {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Nie można pisać do konta dziecka",
        ));
    }

    let mine = state
        .database
        .list_classes_for_user(user_id)
        .await
        .map_err(db_error)?;
    let theirs = state
        .database
        .list_classes_for_user(other_id)
        .await
        .map_err(db_error)?;

    if mine
        .iter()
        .any(|class| theirs.iter().any(|o| o.id == class.id))
    {
        Ok(())
    } else {
        Err(crate::forbidden())
    }
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct HistoryQuery {
    
    #[serde(default)]
    pub after_id: Option<i64>,
    
    #[serde(default)]
    pub limit: Option<i64>,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct MessageBody {
    
    pub body: String,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct ReadRequest {
    
    #[serde(default)]
    pub user_id: Option<i64>,
}
