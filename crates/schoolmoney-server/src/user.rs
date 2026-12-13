use crate::access::AuthUser;
use crate::{APIState, db_error, error, is_email_valid};
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp, Unit, Zoned};
use schoolmoney_db::class_status;
use schoolmoney_db::structs::DBUser;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub fn user() -> Router {
    Router::new()
        .route(
            "/",
            post(register_user)
                .get(get_current_user)
                .put(update_current_user)
                .delete(delete_current_user),
        )
        .route("/login", post(login_user))
        .route("/avatar", get(get_avatar).put(set_avatar))
        .route("/password", put(change_password))
        .route("/children", get(list_children).post(add_child))
        .route(
            "/children/{id}",
            get(get_child).put(update_child).delete(delete_child),
        )
        .route(
            "/children/{id}/avatar",
            get(get_child_avatar).put(set_child_avatar),
        )
}

type Router = axum::Router<APIState>;

const MAX_AVATAR_BYTES: usize = 2 * 1024 * 1024;


#[utoipa::path(
    post,
    path = "/user",
    tag = "Użytkownicy",
    summary = "Rejestracja konta rodzica",
    description = "Tworzy konto dorosłego użytkownika (rodzica) i zwraca token JWT. \
        Opcjonalny parametr `invite` (token zaproszenia) przypisuje konto do klasy.",
    request_body = RegisterUser,
    responses(
        (status = 201, description = "Konto zostało utworzone", body = RegisterResponse),
        (status = 400, description = "Niepoprawne dane wejściowe", body = String),
        (status = 409, description = "Adres email jest już zajęty", body = String)
    )
)]
pub(crate) async fn register_user(
    State(state): State<APIState>,
    Json(params): Json<RegisterUser>,
) -> Response {
    let email = params.email.trim().to_ascii_lowercase();

    if let Err(response) =
        validate_adult(&params.first_name, &params.last_name, params.date_of_birth)
    {
        return response;
    }
    if !is_email_valid(&email) {
        return error(StatusCode::BAD_REQUEST, "Nieprawidłowy adres email");
    }
    if let Err(response) = validate_password(&params.password) {
        return response;
    }

    let user = match DBUser::insert_new(
        params.first_name.trim(),
        params.last_name.trim(),
        &email,
        params.date_of_birth,
        &params.password,
        schoolmoney_db::role::PARENT,
        &state.database,
    )
    .await
    {
        Ok(user) => user,
        Err(err) => return db_error(err),
    };

    
    let invited_class = match params.invite.as_deref() {
        Some(token) if !token.trim().is_empty() => {
            let token = token.trim().to_ascii_uppercase();
            match state.database.resolve_class_code(&token).await {
                Ok(class_id) => {
                    let _ = state.database.mark_invite_used(&token, user.id).await;
                    Some(class_id)
                }
                Err(_) => None,
            }
        }
        _ => None,
    };

    let token = state.jwt_manager.sign_token(&user);
    (
        StatusCode::CREATED,
        Json(RegisterResponse {
            user,
            token,
            invited_class,
        }),
    )
        .into_response()
}


#[utoipa::path(
    post,
    path = "/user/login",
    tag = "Użytkownicy",
    summary = "Logowanie",
    description = "Weryfikuje adres email i hasło, zwraca dane użytkownika oraz token JWT.",
    request_body = LoginUser,
    responses(
        (status = 200, description = "Zalogowano pomyślnie", body = LoginResponse),
        (status = 403, description = "Niepoprawne dane logowania lub konto zablokowane", body = String)
    )
)]
pub(crate) async fn login_user(
    State(state): State<APIState>,
    Json(login): Json<LoginUser>,
) -> Response {
    let email = login.email.trim().to_ascii_lowercase();

    match state.database.get_user_by_email(&email).await {
        Ok(user) => {
            if user.blocked {
                return error(StatusCode::FORBIDDEN, "Konto zostało zablokowane");
            }
            if !user.is_adult() || !user.verify_password(&login.password) {
                return error(StatusCode::FORBIDDEN, "Niepoprawne dane logowania");
            }
            let token = state.jwt_manager.sign_token(&user);
            (StatusCode::OK, Json(LoginResponse { user, token })).into_response()
        }
        Err(schoolmoney_db::DbError::NotFound) => {
            error(StatusCode::FORBIDDEN, "Niepoprawne dane logowania")
        }
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/user",
    tag = "Użytkownicy",
    summary = "Profil zalogowanego użytkownika",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Dane zalogowanego użytkownika", body = DBUser),
        (status = 401, description = "Brak lub niepoprawny token", body = String),
        (status = 403, description = "Konto zablokowane", body = String)
    )
)]
pub(crate) async fn get_current_user(AuthUser(user): AuthUser) -> Response {
    Json(user).into_response()
}


#[utoipa::path(
    put,
    path = "/user",
    tag = "Użytkownicy",
    summary = "Edycja profilu",
    description = "Aktualizuje wybrane pola profilu. Avatar przekazywany jest jako tekst Base64.",
    security(("bearer_auth" = [])),
    request_body = UpdateProfile,
    responses(
        (status = 200, description = "Zaktualizowany profil", body = DBUser),
        (status = 400, description = "Niepoprawne dane", body = String),
        (status = 401, description = "Brak lub niepoprawny token", body = String),
        (status = 403, description = "Konto zablokowane", body = String),
        (status = 409, description = "Adres email jest już zajęty", body = String)
    )
)]
pub(crate) async fn update_current_user(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Json(params): Json<UpdateProfile>,
) -> Response {
    let first_name = params
        .first_name
        .as_deref()
        .map(str::trim)
        .unwrap_or(&user.first_name);
    let last_name = params
        .last_name
        .as_deref()
        .map(str::trim)
        .unwrap_or(&user.last_name);
    let date_of_birth = params.date_of_birth.unwrap_or(user.date_of_birth);
    let email = params
        .email
        .as_deref()
        .map(|email| email.trim().to_ascii_lowercase());

    if let Err(response) = validate_adult(first_name, last_name, date_of_birth) {
        return response;
    }
    if let Some(email) = &email
        && !is_email_valid(email)
    {
        return error(StatusCode::BAD_REQUEST, "Nieprawidłowy adres email");
    }

    if let Err(err) = state
        .database
        .update_user_profile(
            user.id,
            first_name,
            last_name,
            date_of_birth,
            email.as_deref(),
        )
        .await
    {
        return db_error(err);
    }

    if let Some(password) = &params.password {
        if let Err(response) = validate_password(password) {
            return response;
        }
        if let Err(err) = state.database.update_user_password(user.id, password).await {
            return db_error(err);
        }
    }

    if let Some(avatar) = &params.avatar {
        match decode_avatar(avatar) {
            Ok(bytes) => {
                if let Err(err) = state
                    .database
                    .update_user_avatar(user.id, Some(&bytes))
                    .await
                {
                    return db_error(err);
                }
            }
            Err(response) => return response,
        }
    }

    match state.database.get_user(user.id).await {
        Ok(user) => Json(user).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    delete,
    path = "/user",
    tag = "Użytkownicy",
    summary = "Usunięcie konta",
    description = "Trwale usuwa konto zalogowanego użytkownika wraz z powiązanymi danymi.",
    security(("bearer_auth" = [])),
    responses(
        (status = 204, description = "Konto zostało usunięte"),
        (status = 401, description = "Brak lub niepoprawny token", body = String)
    )
)]
pub(crate) async fn delete_current_user(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
) -> Response {
    match state.database.delete_user(user.id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    put,
    path = "/user/password",
    tag = "Użytkownicy",
    summary = "Zmiana hasła",
    security(("bearer_auth" = [])),
    request_body = ChangePassword,
    responses(
        (status = 204, description = "Hasło zostało zmienione"),
        (status = 400, description = "Nowe hasło nie spełnia wymagań", body = String),
        (status = 403, description = "Niepoprawne obecne hasło", body = String)
    )
)]
pub(crate) async fn change_password(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Json(params): Json<ChangePassword>,
) -> Response {
    if !user.verify_password(&params.current_password) {
        return error(StatusCode::FORBIDDEN, "Niepoprawne hasło");
    }
    if let Err(response) = validate_password(&params.new_password) {
        return response;
    }
    match state
        .database
        .update_user_password(user.id, &params.new_password)
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/user/avatar",
    tag = "Użytkownicy",
    summary = "Pobranie avatara",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Obraz avatara", body = Vec<u8>, content_type = "application/octet-stream"),
        (status = 404, description = "Użytkownik nie ma avatara", body = String)
    )
)]
pub(crate) async fn get_avatar(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
) -> Response {
    match state.database.get_user(user.id).await {
        Ok(user) => match user.avatar {
            Some(avatar) => image_response(avatar),
            None => StatusCode::NOT_FOUND.into_response(),
        },
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    put,
    path = "/user/avatar",
    tag = "Użytkownicy",
    summary = "Ustawienie avatara",
    description = "Przyjmuje surowe bajty obrazu (PNG/JPEG/GIF/WebP) lub tekst Base64.",
    security(("bearer_auth" = [])),
    request_body(content = Vec<u8>, content_type = "application/octet-stream", description = "Surowe bajty obrazu lub tekst Base64"),
    responses(
        (status = 204, description = "Avatar został zapisany"),
        (status = 400, description = "Niepoprawne dane avatara", body = String),
        (status = 413, description = "Avatar jest za duży", body = String)
    )
)]
pub(crate) async fn set_avatar(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    body: Bytes,
) -> Response {
    let bytes = match parse_avatar_body(&body) {
        Ok(bytes) => bytes,
        Err(response) => return response,
    };
    match state
        .database
        .update_user_avatar(user.id, Some(&bytes))
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/user/children",
    tag = "Użytkownicy",
    summary = "Lista dzieci",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Lista dzieci rodzica", body = Vec<DBUser>),
        (status = 401, description = "Brak lub niepoprawny token", body = String)
    )
)]
pub(crate) async fn list_children(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
) -> Response {
    match state.database.list_children(user.id).await {
        Ok(children) => Json(children).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/user/children/{id}",
    tag = "Użytkownicy",
    summary = "Szczegóły dziecka",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator dziecka")
    ),
    responses(
        (status = 200, description = "Dane dziecka", body = DBUser),
        (status = 403, description = "Dziecko należy do innego rodzica", body = String),
        (status = 404, description = "Nie znaleziono dziecka", body = String)
    )
)]
pub(crate) async fn get_child(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    match crate::access::own_child(&state.database, &user, id).await {
        Ok(child) => Json(child).into_response(),
        Err(response) => response,
    }
}


#[utoipa::path(
    post,
    path = "/user/children",
    tag = "Użytkownicy",
    summary = "Dodanie dziecka",
    description = "Tworzy profil dziecka. Opcjonalny `class_code` (kod klasy lub token zaproszenia) \
        od razu przypisuje dziecko do klasy ze statusem `pending`.",
    security(("bearer_auth" = [])),
    request_body = NewChild,
    responses(
        (status = 201, description = "Dziecko zostało dodane", body = DBUser),
        (status = 400, description = "Niepoprawne dane dziecka", body = String),
        (status = 404, description = "Nie znaleziono klasy o podanym kodzie", body = String)
    )
)]
pub(crate) async fn add_child(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Json(params): Json<NewChild>,
) -> Response {
    if let Err(response) =
        validate_child(&params.first_name, &params.last_name, params.date_of_birth)
    {
        return response;
    }

    let child = match DBUser::insert_child(
        user.id,
        params.first_name.trim(),
        params.last_name.trim(),
        params.date_of_birth,
        &state.database,
    )
    .await
    {
        Ok(child) => child,
        Err(err) => return db_error(err),
    };

    
    if let Some(code) = params.class_code.as_deref()
        && !code.trim().is_empty()
    {
        match state.database.resolve_class_code(code).await {
            Ok(class_id) => {
                if let Err(err) = state
                    .database
                    .assign_child_to_class(child.id, class_id, class_status::PENDING)
                    .await
                {
                    return db_error(err);
                }
                let _ = state.database.mark_invite_used(code, user.id).await;
            }
            Err(err) => return db_error(err),
        }
    }

    match state.database.get_user(child.id).await {
        Ok(child) => (StatusCode::CREATED, Json(child)).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    put,
    path = "/user/children/{id}",
    tag = "Użytkownicy",
    summary = "Edycja dziecka",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator dziecka")
    ),
    request_body = UpdateChild,
    responses(
        (status = 200, description = "Zaktualizowane dane dziecka", body = DBUser),
        (status = 400, description = "Niepoprawne dane", body = String),
        (status = 403, description = "Dziecko należy do innego rodzica", body = String),
        (status = 404, description = "Nie znaleziono dziecka", body = String)
    )
)]
pub(crate) async fn update_child(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
    Json(params): Json<UpdateChild>,
) -> Response {
    let child = match crate::access::own_child(&state.database, &user, id).await {
        Ok(child) => child,
        Err(response) => return response,
    };

    let first_name = params
        .first_name
        .as_deref()
        .map(str::trim)
        .unwrap_or(&child.first_name);
    let last_name = params
        .last_name
        .as_deref()
        .map(str::trim)
        .unwrap_or(&child.last_name);
    let date_of_birth = params.date_of_birth.unwrap_or(child.date_of_birth);

    if let Err(response) = validate_child(first_name, last_name, date_of_birth) {
        return response;
    }

    if let Err(err) = state
        .database
        .update_user_profile(child.id, first_name, last_name, date_of_birth, None)
        .await
    {
        return db_error(err);
    }

    if let Some(avatar) = &params.avatar {
        match decode_avatar(avatar) {
            Ok(bytes) => {
                if let Err(err) = state
                    .database
                    .update_user_avatar(child.id, Some(&bytes))
                    .await
                {
                    return db_error(err);
                }
            }
            Err(response) => return response,
        }
    }

    match state.database.get_user(child.id).await {
        Ok(child) => Json(child).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    delete,
    path = "/user/children/{id}",
    tag = "Użytkownicy",
    summary = "Usunięcie dziecka",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator dziecka")
    ),
    responses(
        (status = 204, description = "Dziecko zostało usunięte"),
        (status = 403, description = "Dziecko należy do innego rodzica", body = String),
        (status = 404, description = "Nie znaleziono dziecka", body = String)
    )
)]
pub(crate) async fn delete_child(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    let child = match crate::access::own_child(&state.database, &user, id).await {
        Ok(child) => child,
        Err(response) => return response,
    };
    match state.database.delete_user(child.id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/user/children/{id}/avatar",
    tag = "Użytkownicy",
    summary = "Pobranie avatara dziecka",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator dziecka")
    ),
    responses(
        (status = 200, description = "Obraz avatara", body = Vec<u8>, content_type = "application/octet-stream"),
        (status = 403, description = "Dziecko należy do innego rodzica", body = String),
        (status = 404, description = "Dziecko nie ma avatara", body = String)
    )
)]
pub(crate) async fn get_child_avatar(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    let child = match crate::access::own_child(&state.database, &user, id).await {
        Ok(child) => child,
        Err(response) => return response,
    };
    match child.avatar {
        Some(avatar) => image_response(avatar),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}


#[utoipa::path(
    put,
    path = "/user/children/{id}/avatar",
    tag = "Użytkownicy",
    summary = "Ustawienie avatara dziecka",
    description = "Przyjmuje surowe bajty obrazu lub tekst Base64.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator dziecka")
    ),
    request_body(content = Vec<u8>, content_type = "application/octet-stream", description = "Surowe bajty obrazu lub tekst Base64"),
    responses(
        (status = 204, description = "Avatar został zapisany"),
        (status = 400, description = "Niepoprawne dane avatara", body = String),
        (status = 403, description = "Dziecko należy do innego rodzica", body = String),
        (status = 413, description = "Avatar jest za duży", body = String)
    )
)]
pub(crate) async fn set_child_avatar(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
    body: Bytes,
) -> Response {
    let child = match crate::access::own_child(&state.database, &user, id).await {
        Ok(child) => child,
        Err(response) => return response,
    };
    let bytes = match parse_avatar_body(&body) {
        Ok(bytes) => bytes,
        Err(response) => return response,
    };
    match state
        .database
        .update_user_avatar(child.id, Some(&bytes))
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}

fn image_response(bytes: Vec<u8>) -> Response {
    let content_type = match bytes.as_slice() {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xFF, 0xD8, ..] => "image/jpeg",
        [b'G', b'I', b'F', ..] => "image/gif",
        [b'R', b'I', b'F', b'F', ..] => "image/webp",
        _ => "application/octet-stream",
    };

    ([(header::CONTENT_TYPE, content_type)], bytes).into_response()
}


fn parse_avatar_body(body: &Bytes) -> Result<Vec<u8>, Response> {
    if body.len() > MAX_AVATAR_BYTES {
        return Err(error(StatusCode::PAYLOAD_TOO_LARGE, "Avatar jest za duży"));
    }
    if body.is_empty() {
        return Err(error(StatusCode::BAD_REQUEST, "Brak danych avatara"));
    }
    if looks_like_image(body) {
        return Ok(body.to_vec());
    }

    let text = String::from_utf8_lossy(body);
    if text.trim().is_empty() {
        return Err(error(StatusCode::BAD_REQUEST, "Brak danych avatara"));
    }
    decode_avatar(&text)
}

fn looks_like_image(bytes: &[u8]) -> bool {
    matches!(
        bytes,
        [0x89, b'P', b'N', b'G', ..]
            | [0xFF, 0xD8, ..]
            | [b'G', b'I', b'F', ..]
            | [b'R', b'I', b'F', b'F', ..]
    )
}

fn decode_avatar(input: &str) -> Result<Vec<u8>, Response> {
    let data = input
        .split_once(',')
        .filter(|(prefix, _)| prefix.starts_with("data:"))
        .map(|(_, data)| data)
        .unwrap_or(input);

    let bytes = STANDARD
        .decode(data.trim())
        .map_err(|_| error(StatusCode::BAD_REQUEST, "Niepoprawne dane avatara"))?;

    if bytes.len() > MAX_AVATAR_BYTES {
        return Err(error(StatusCode::PAYLOAD_TOO_LARGE, "Avatar jest za duży"));
    }
    Ok(bytes)
}

fn validate_password(password: &str) -> Result<(), Response> {
    if password.len() < 8 {
        return Err(error(StatusCode::BAD_REQUEST, "Hasło jest za krótkie"));
    }
    if password.len() > 64 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Hasło jest za długie (maks. 64 znaki)",
        ));
    }
    Ok(())
}

fn validate_adult(first_name: &str, last_name: &str, date_of_birth: i64) -> Result<(), Response> {
    validate_names(first_name, last_name)?;
    check_age(date_of_birth, 18, 120)
}

pub(crate) fn validate_child(
    first_name: &str,
    last_name: &str,
    date_of_birth: i64,
) -> Result<(), Response> {
    validate_names(first_name, last_name)?;
    check_age(date_of_birth, 4, 20)
}
fn validate_names(first_name: &str, last_name: &str) -> Result<(), Response> {
    if !(2..32).contains(&first_name.trim().len()) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Niepoprawna długość imienia",
        ));
    }
    if !(2..32).contains(&last_name.trim().len()) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Niepoprawna długość nazwiska",
        ));
    }
    Ok(())
}

fn check_age(date_of_birth: i64, min: i64, max: i64) -> Result<(), Response> {
    let Ok(timestamp) = Timestamp::from_second(date_of_birth) else {
        return Err(error(StatusCode::BAD_REQUEST, "Niepoprawny format daty"));
    };

    let date = timestamp.to_zoned(TimeZone::UTC);
    let now = Zoned::now().with_time_zone(TimeZone::UTC);
    let age = date
        .until((Unit::Year, &now))
        .unwrap_or(Span::new())
        .get_years() as i64;

    if age < min || age > max {
        return Err(error(StatusCode::BAD_REQUEST, "Niepoprawna data urodzenia"));
    }
    Ok(())
}


#[derive(Serialize, ToSchema)]
pub(crate) struct RegisterResponse {
    
    pub user: DBUser,
    
    pub token: String,
    
    pub invited_class: Option<i64>,
}


#[derive(Serialize, ToSchema)]
pub(crate) struct LoginResponse {
    
    pub user: DBUser,
    
    pub token: String,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct LoginUser {
    
    pub email: String,
    
    pub password: String,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct RegisterUser {
    
    pub first_name: String,
    
    pub last_name: String,
    
    pub email: String,
    
    pub password: String,
    
    pub date_of_birth: i64,
    
    #[serde(default)]
    pub invite: Option<String>,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct UpdateProfile {
    
    #[serde(default)]
    pub first_name: Option<String>,
    
    #[serde(default)]
    pub last_name: Option<String>,
    
    #[serde(default)]
    pub email: Option<String>,
    
    #[serde(default)]
    pub date_of_birth: Option<i64>,
    
    #[serde(default)]
    pub password: Option<String>,
    
    #[serde(default)]
    pub avatar: Option<String>,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct ChangePassword {
    
    pub current_password: String,
    
    pub new_password: String,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct NewChild {
    
    pub first_name: String,
    
    pub last_name: String,
    
    pub date_of_birth: i64,
    
    #[serde(default)]
    pub class_code: Option<String>,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct UpdateChild {
    
    #[serde(default)]
    pub first_name: Option<String>,
    
    #[serde(default)]
    pub last_name: Option<String>,
    
    #[serde(default)]
    pub date_of_birth: Option<i64>,
    
    #[serde(default)]
    pub avatar: Option<String>,
}
