
#![allow(clippy::result_large_err)]

mod access;
mod admin;
mod chat;
mod class;
mod finance;
mod fundraiser;
mod openapi;
mod report;
mod user;

use axum::body::Body;
use axum::extract::Request;
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router, middleware, serve};
use log::{error, info, warn};
use schoolmoney_auth::JWTManager;
use schoolmoney_db::{DatabaseConnection, DbError};
use serde_json::json;
use std::process::exit;
use std::sync::Arc;
use tokio::net::TcpListener;
use utoipa::OpenApi;

pub(crate) type APIState = Arc<ServerData>;

pub(crate) struct ServerData {
    pub jwt_manager: JWTManager,
    pub database: DatabaseConnection,
}

pub async fn start() {
    let jwt_secret = std::env::var("JWT_SECRET")
        .ok()
        .or_else(|| option_env!("JWT_SECRET").map(str::to_string))
        .unwrap_or_else(|| {
            warn!("JWT_SECRET nie jest ustawiony - używany jest klucz deweloperski");
            "c2Nob29sbW9uZXktZGV2ZWxvcG1lbnQtc2VjcmV0LWtleS1jaGFuZ2UtaW4tcHJvZHVjdGlvbi0xMjM0NTY3ODkw"
                .to_string()
        });

    let jwt_manager = JWTManager::new(&jwt_secret);
    let Ok(database) = DatabaseConnection::new().await else {
        error!("Nie udało się połączyć z bazą danych");
        exit(-1);
    };

    admin::ensure_defaults(&database).await;

    let state = Arc::new(ServerData {
        jwt_manager,
        database,
    });

    start_server(state).await
}

async fn start_server(state: Arc<ServerData>) {
    let app = Router::new()
        .route("/", get(info_route))
        .route("/test", get(test_route))
        .nest("/user", user::user())
        .nest("/class", class::class())
        .nest("/fundraiser", fundraiser::fundraiser())
        .nest("/account", finance::account())
        .nest("/report", report::report())
        .nest("/chat", chat::chat())
        .nest("/admin", admin::admin())
        .merge(
            utoipa_swagger_ui::SwaggerUi::new("/swagger")
                .url("/api-docs/openapi.json", openapi::ApiDoc::openapi()),
        )
        .fallback(not_found)
        .layer(middleware::from_fn(cors))
        .with_state(state);

    let address = std::env::var("SERVER_ADDRESS").unwrap_or_else(|_| "127.0.0.1:8080".to_string());
    let listener = TcpListener::bind(&address)
        .await
        .unwrap_or_else(|err| panic!("Nie można otworzyć portu {address}: {err}"));

    info!("Serwer SchoolMoney nasłuchuje na http://localhost:8080");
    info!("Dokumentacja Swagger UI: http:localhost:8080/swagger");
    serve(listener, app).await.unwrap();
}


#[derive(serde::Serialize, utoipa::ToSchema)]
pub(crate) struct InfoResponse {
    
    name: String,
    
    version: String,
    
    currency: String,
    
    money_unit: String,
    
    endpoints: Vec<String>,
}


#[utoipa::path(
    get,
    path = "/",
    tag = "System",
    summary = "Informacje o API",
    description = "Zwraca nazwę, wersję, walutę i listę głównych prefiksów endpointów.",
    responses(
        (status = 200, description = "Informacje o API", body = InfoResponse)
    )
)]
pub(crate) async fn info_route() -> Response {
    Json(json!(InfoResponse {
        name: "SchoolMoney API".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        currency: "PLN".to_string(),
        money_unit: "grosze".to_string(),
        endpoints: [
            "/user",
            "/class",
            "/fundraiser",
            "/account",
            "/report",
            "/chat",
            "/admin"
        ]
        .iter()
        .map(|endpoint| endpoint.to_string())
        .collect(),
    }))
    .into_response()
}

async fn test_route() -> &'static str {
    "hello"
}

async fn not_found(request: Request) -> Response {
    (
        StatusCode::NOT_FOUND,
        format!("Nie znaleziono zasobu: {}", request.uri().path()),
    )
        .into_response()
}


async fn cors(request: Request, next: Next) -> Response {
    let is_preflight = request.method() == Method::OPTIONS;

    let mut response = if is_preflight {
        Response::builder()
            .status(StatusCode::NO_CONTENT)
            .body(Body::empty())
            .unwrap()
    } else {
        next.run(request).await
    };

    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("Authorization, Content-Type"),
    );
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("Content-Disposition"),
    );
    headers.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        HeaderValue::from_static("86400"),
    );
    let _ = (AUTHORIZATION, CONTENT_TYPE);

    response
}


pub(crate) fn error(status: StatusCode, message: &str) -> Response {
    (status, message.to_string()).into_response()
}


pub(crate) fn db_error(err: DbError) -> Response {
    match err {
        DbError::NotFound => error(StatusCode::NOT_FOUND, "Nie znaleziono"),
        DbError::NotUnique => error(StatusCode::CONFLICT, "Taki rekord już istnieje"),
        DbError::InvalidRef => error(StatusCode::BAD_REQUEST, "Niepoprawne odwołanie"),
        DbError::InsufficientFunds => error(StatusCode::BAD_REQUEST, "Za mało środków na koncie"),
        DbError::Conflict => error(StatusCode::CONFLICT, "Operacja niedozwolona w tym stanie"),
        DbError::Connection => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się połączyć z bazą danych",
        ),
    }
}

pub(crate) fn forbidden() -> Response {
    error(StatusCode::FORBIDDEN, "Brak uprawnień do tego zasobu")
}

pub(crate) fn unauthorized() -> Response {
    error(StatusCode::UNAUTHORIZED, "Wymagane zalogowanie")
}


pub fn is_email_valid(email: &str) -> bool {
    let mut checking_domain = false;
    let mut expect_char = true;
    for c in email.chars() {
        if !c.is_ascii()
            || (expect_char && !c.is_ascii_alphanumeric())
            || (checking_domain && c == '@')
        {
            return false;
        }
        if expect_char {
            if c.is_ascii_alphanumeric() {
                expect_char = false;
                continue;
            }
            return false;
        }
        if checking_domain && c == '.' {
            expect_char = true;
        } else if c == '@' {
            checking_domain = true;
            expect_char = true;
        }
    }
    !expect_char && checking_domain
}
