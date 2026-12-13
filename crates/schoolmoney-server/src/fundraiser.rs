use crate::access::{AuthUser, class_owner, fundraiser_access, fundraiser_owner};
use crate::{APIState, db_error, error, forbidden};
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use schoolmoney_db::structs::{
    DBClass, DBFundraiser, DBFundraiserDeposit, DBFundraiserInvoice, DBFundraiserPayment,
    DBFundraiserWithdrawal,
};
use schoolmoney_db::{DatabaseConnection, Money};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;

pub fn fundraiser() -> axum::Router<APIState> {
    axum::Router::new()
        .route("/", post(create_fundraiser).get(list_fundraisers))
        .route(
            "/{id}",
            get(fundraiser_details)
                .put(update_fundraiser)
                .delete(delete_fundraiser),
        )
        .route("/{id}/logo", get(get_logo).put(set_logo))
        .route("/{id}/pay", post(pay))
        .route("/{id}/deposit", post(deposit))
        .route("/{id}/withdraw", post(withdraw))
        .route("/{id}/close", post(close))
        .route("/{id}/payments", get(list_payments))
        .route("/{id}/deposits", get(list_deposits))
        .route("/{id}/invoices", get(list_invoices).post(add_invoice))
        .route(
            "/{id}/invoices/{invoice_id}",
            get(get_invoice).delete(delete_invoice),
        )
        .route("/{id}/invoices/{invoice_id}/file", get(invoice_file))
}


#[utoipa::path(
    post,
    path = "/fundraiser",
    tag = "Zbiórki",
    summary = "Utworzenie zbiórki",
    description = "Tworzy zbiórkę w klasie i zakłada dedykowane konto bankowe. \
        Dostępne wyłącznie dla Skarbnika klasy. Logo przekazywane jest jako tekst Base64.",
    security(("bearer_auth" = [])),
    request_body = NewFundraiser,
    responses(
        (status = 201, description = "Zbiórka została utworzona", body = DBFundraiser),
        (status = 400, description = "Niepoprawne dane zbiórki", body = String),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono klasy", body = String)
    )
)]
pub(crate) async fn create_fundraiser(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Json(params): Json<NewFundraiser>,
) -> Response {
    if let Err(response) = class_owner(&state.database, &user, params.class_id).await {
        return response;
    }
    if let Err(response) = validate_fundraiser_fields(
        &params.title,
        &params.goal,
        params.amount_per_child,
        params.starts_at,
        params.ends_at,
    ) {
        return response;
    }

    let logo = match params.logo.as_deref().map(decode_base64) {
        Some(Ok(bytes)) => Some(bytes),
        Some(Err(response)) => return response,
        None => None,
    };

    let result = state
        .database
        .create_fundraiser(schoolmoney_db::fundraisers::NewFundraiser {
            class_id: params.class_id,
            author_id: user.id,
            title: params.title.trim(),
            goal: params.goal.trim(),
            description: params.description.as_deref().map(str::trim),
            logo: logo.as_deref(),
            amount_per_child: params.amount_per_child,
            starts_at: params.starts_at,
            ends_at: params.ends_at,
        })
        .await;

    match result {
        Ok(fundraiser) => (StatusCode::CREATED, Json(fundraiser)).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/fundraiser",
    tag = "Zbiórki",
    summary = "Lista zbiórek",
    description = "Bez parametru `class_id` zwraca wszystkie zbiórki dostępne dla użytkownika; \
        z parametrem – zbiórki wskazanej klasy.",
    security(("bearer_auth" = [])),
    params(
        ("class_id" = Option<i64>, Query, description = "Filtruj po identyfikatorze klasy")
    ),
    responses(
        (status = 200, description = "Lista zbiórek", body = Vec<DBFundraiser>),
        (status = 403, description = "Brak dostępu do klasy", body = String)
    )
)]
pub(crate) async fn list_fundraisers(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Query(params): Query<ListFundraisers>,
) -> Response {
    let result = match params.class_id {
        Some(class_id) => {
            if let Err(response) =
                crate::access::class_access(&state.database, &user, class_id).await
            {
                return response;
            }
            state.database.list_fundraisers_for_class(class_id).await
        }
        None => state.database.list_fundraisers_for_user(user.id).await,
    };

    match result {
        Ok(fundraisers) => Json(fundraisers).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/fundraiser/{id}",
    tag = "Zbiórki",
    summary = "Szczegóły zbiórki",
    description = "Zwraca pełne dane zbiórki: postęp dzieci, wpłaty, wypłaty, faktury i saldo konta.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki")
    ),
    responses(
        (status = 200, description = "Szczegóły zbiórki", body = FundraiserDetails),
        (status = 403, description = "Brak dostępu do zbiórki", body = String),
        (status = 404, description = "Nie znaleziono zbiórki", body = String)
    )
)]
pub(crate) async fn fundraiser_details(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    let (fundraiser, class) = match fundraiser_access(&state.database, &user, id).await {
        Ok(found) => found,
        Err(response) => return response,
    };

    match build_details(&state.database, fundraiser, class, user.id).await {
        Ok(details) => Json(details).into_response(),
        Err(response) => response,
    }
}


#[utoipa::path(
    put,
    path = "/fundraiser/{id}",
    tag = "Zbiórki",
    summary = "Edycja zbiórki",
    description = "Aktualizuje wybrane pola zbiórki. Dostępne wyłącznie dla autora zbiórki. \
        Logo przekazywane jest jako tekst Base64.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki")
    ),
    request_body = UpdateFundraiser,
    responses(
        (status = 200, description = "Zaktualizowana zbiórka", body = DBFundraiser),
        (status = 400, description = "Niepoprawne dane zbiórki", body = String),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono zbiórki", body = String)
    )
)]
pub(crate) async fn update_fundraiser(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
    Json(params): Json<UpdateFundraiser>,
) -> Response {
    let (fundraiser, _) = match fundraiser_owner(&state.database, &user, id).await {
        Ok(found) => found,
        Err(response) => return response,
    };

    let title = params.title.as_deref().unwrap_or(&fundraiser.title);
    let goal = params.goal.as_deref().unwrap_or(&fundraiser.goal);
    let description = params
        .description
        .as_deref()
        .or(fundraiser.description.as_deref());
    let amount_per_child = params
        .amount_per_child
        .unwrap_or(fundraiser.amount_per_child);
    let starts_at = params.starts_at.unwrap_or(fundraiser.starts_at);
    let ends_at = params.ends_at.unwrap_or(fundraiser.ends_at);

    if let Err(response) =
        validate_fundraiser_fields(title, goal, amount_per_child, starts_at, ends_at)
    {
        return response;
    }

    if let Err(err) = state
        .database
        .update_fundraiser(
            id,
            title.trim(),
            goal.trim(),
            description.map(str::trim),
            amount_per_child,
            starts_at,
            ends_at,
        )
        .await
    {
        return db_error(err);
    }

    if let Some(logo) = &params.logo {
        match decode_base64(logo) {
            Ok(bytes) => {
                if let Err(err) = state
                    .database
                    .update_fundraiser_logo(id, Some(&bytes))
                    .await
                {
                    return db_error(err);
                }
            }
            Err(response) => return response,
        }
    }

    match state.database.get_fundraiser(id).await {
        Ok(fundraiser) => Json(fundraiser).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    delete,
    path = "/fundraiser/{id}",
    tag = "Zbiórki",
    summary = "Usunięcie zbiórki",
    description = "Usuwa zbiórkę. Nie można usunąć zbiórki, na której konta pozostały środki.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki")
    ),
    responses(
        (status = 204, description = "Zbiórka została usunięta"),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono zbiórki", body = String),
        (status = 409, description = "Na zbiórce znajdują się środki", body = String)
    )
)]
pub(crate) async fn delete_fundraiser(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    if let Err(response) = fundraiser_owner(&state.database, &user, id).await {
        return response;
    }

    match state.database.fundraiser_account(id).await {
        Ok(account) if account.balance > 0 => {
            return error(
                StatusCode::CONFLICT,
                "Nie można usunąć zbiórki, na której znajdują się środki. Najpierw ją zamknij",
            );
        }
        Ok(_) => {}
        Err(err) => return db_error(err),
    }

    match state.database.delete_fundraiser(id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/fundraiser/{id}/logo",
    tag = "Zbiórki",
    summary = "Pobranie logo zbiórki",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki")
    ),
    responses(
        (status = 200, description = "Obraz logo", body = Vec<u8>, content_type = "application/octet-stream"),
        (status = 403, description = "Brak dostępu do zbiórki", body = String),
        (status = 404, description = "Zbiórka nie ma logo", body = String)
    )
)]
pub(crate) async fn get_logo(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    let (fundraiser, _) = match fundraiser_access(&state.database, &user, id).await {
        Ok(found) => found,
        Err(response) => return response,
    };

    match fundraiser.logo {
        Some(logo) => {
            let content_type = match logo.as_slice() {
                [0x89, b'P', b'N', b'G', ..] => "image/png",
                [0xFF, 0xD8, ..] => "image/jpeg",
                [b'G', b'I', b'F', ..] => "image/gif",
                _ => "application/octet-stream",
            };
            ([(header::CONTENT_TYPE, content_type)], logo).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}


#[utoipa::path(
    put,
    path = "/fundraiser/{id}/logo",
    tag = "Zbiórki",
    summary = "Ustawienie logo zbiórki",
    description = "Przyjmuje surowe bajty obrazu (PNG/JPEG/GIF) lub tekst Base64. Maks. 4 MB.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki")
    ),
    request_body(content = Vec<u8>, content_type = "application/octet-stream", description = "Surowe bajty obrazu lub tekst Base64"),
    responses(
        (status = 204, description = "Logo zostało zapisane"),
        (status = 400, description = "Niepoprawne dane obrazu", body = String),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 413, description = "Logo jest za duże", body = String)
    )
)]
pub(crate) async fn set_logo(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
    body: Bytes,
) -> Response {
    if let Err(response) = fundraiser_owner(&state.database, &user, id).await {
        return response;
    }
    if body.len() > MAX_FILE_BYTES {
        return error(StatusCode::PAYLOAD_TOO_LARGE, "Logo jest za duże");
    }
    let bytes = if matches!(
        body.as_ref(),
        [0x89, b'P', b'N', b'G', ..] | [0xFF, 0xD8, ..] | [b'G', b'I', b'F', ..]
    ) {
        body.to_vec()
    } else {
        match decode_base64(&String::from_utf8_lossy(&body)) {
            Ok(bytes) => bytes,
            Err(response) => return response,
        }
    };

    match state
        .database
        .update_fundraiser_logo(id, Some(&bytes))
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/fundraiser/{id}/pay",
    tag = "Zbiórki",
    summary = "Wpłata na zbiórkę",
    description = "Rejestruje wpłatę za dziecko. Brak kwoty oznacza dopłatę pozostałej części. \
        Wymaga członkostwa w klasie lub uprawnień administratora.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki")
    ),
    request_body = PayRequest,
    responses(
        (status = 201, description = "Wpłata została zarejestrowana", body = PayResponse),
        (status = 400, description = "Niepoprawne dane wpłaty", body = String),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono zbiórki lub dziecka", body = String),
        (status = 409, description = "Zbiórka jest już w pełni opłacona", body = String)
    )
)]
pub(crate) async fn pay(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
    Json(params): Json<PayRequest>,
) -> Response {
    let (fundraiser, class) = match fundraiser_access(&state.database, &user, id).await {
        Ok(found) => found,
        Err(response) => return response,
    };

    let is_member = state
        .database
        .is_class_member(class.id, user.id)
        .await
        .unwrap_or(false);
    if !is_member && !user.is_admin() {
        return forbidden();
    }

    let amount = match params.amount {
        Some(amount) => amount,
        None => {
            let paid = match state.database.paid_for_child(id, params.child_id).await {
                Ok(paid) => paid,
                Err(err) => return db_error(err),
            };
            let remaining = fundraiser.amount_per_child - paid;
            if remaining <= 0 {
                return error(StatusCode::CONFLICT, "Dziecko ma już opłaconą całą zbiórkę");
            }
            remaining
        }
    };

    match state
        .database
        .pay_fundraiser(id, params.child_id, user.id, amount)
        .await
    {
        Ok(payment) => {
            let paid = state
                .database
                .paid_for_child(id, params.child_id)
                .await
                .unwrap_or(0);
            (
                StatusCode::CREATED,
                Json(PayResponse {
                    payment,
                    paid,
                    amount_per_child: fundraiser.amount_per_child,
                }),
            )
                .into_response()
        }
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/fundraiser/{id}/deposit",
    tag = "Zbiórki",
    summary = "Zasilenie zbiórki",
    description = "Skarbnik przelewa środki z konta osobistego (lub wskazanego IBAN) na konto zbiórki.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki")
    ),
    request_body = FundraiserDepositRequest,
    responses(
        (status = 200, description = "Środki zostały przelane", body = DepositResponse),
        (status = 400, description = "Niepoprawna kwota", body = String),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono zbiórki lub konta", body = String)
    )
)]
pub(crate) async fn deposit(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
    Json(params): Json<FundraiserDepositRequest>,
) -> Response {
    if let Err(response) = fundraiser_owner(&state.database, &user, id).await {
        return response;
    }
    if params.amount <= 0 {
        return error(StatusCode::BAD_REQUEST, "Kwota musi być dodatnia");
    }

    let from = match params.from_iban {
        Some(iban) => match state.database.get_account_by_iban(&iban).await {
            Ok(account) => account,
            Err(err) => return db_error(err),
        },
        None => match state.database.personal_account(user.id).await {
            Ok(account) => account,
            Err(err) => return db_error(err),
        },
    };

    if from.owner_id != Some(user.id) && !user.is_admin() {
        return forbidden();
    }

    let title = params
        .title
        .unwrap_or_else(|| "Wpłata Skarbnika na zbiórkę".to_string());

    match state
        .database
        .deposit_to_fundraiser(id, user.id, from.id, params.amount, &title)
        .await
    {
        Ok(deposit) => Json(DepositResponse {
            deposit_id: deposit.id,
            transfer_id: deposit.transfer_id,
        })
        .into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/fundraiser/{id}/withdraw",
    tag = "Zbiórki",
    summary = "Wypłata środków ze zbiórki",
    description = "Przelewa środki z konta zbiórki na konto osobiste Skarbnika (lub wskazany IBAN).",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki")
    ),
    request_body = WithdrawRequest,
    responses(
        (status = 201, description = "Wypłata została wykonana", body = DBFundraiserWithdrawal),
        (status = 400, description = "Niepoprawna kwota lub brak środków", body = String),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono zbiórki lub konta", body = String)
    )
)]
pub(crate) async fn withdraw(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
    Json(params): Json<WithdrawRequest>,
) -> Response {
    if let Err(response) = fundraiser_owner(&state.database, &user, id).await {
        return response;
    }
    if params.amount <= 0 {
        return error(StatusCode::BAD_REQUEST, "Kwota musi być dodatnia");
    }

    let to = match params.to_iban {
        Some(iban) => match state.database.get_account_by_iban(&iban).await {
            Ok(account) => account,
            Err(err) => return db_error(err),
        },
        None => match state.database.personal_account(user.id).await {
            Ok(account) => account,
            Err(err) => return db_error(err),
        },
    };

    let title = params
        .title
        .unwrap_or_else(|| "Wypłata ze zbiórki".to_string());

    match state
        .database
        .withdraw_from_fundraiser(id, user.id, to.id, params.amount, &title)
        .await
    {
        Ok(withdrawal) => (StatusCode::CREATED, Json(withdrawal)).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/fundraiser/{id}/close",
    tag = "Zbiórki",
    summary = "Zamknięcie zbiórki",
    description = "Zamyka zbiórkę i zwraca proporcjonalnie nadwyżkę wpłat rodzicom \
        (lub autorowi, jeśli nie było wpłat).",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki")
    ),
    responses(
        (status = 200, description = "Zbiórka została zamknięta", body = DBFundraiser),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono zbiórki", body = String),
        (status = 409, description = "Zbiórka jest już zamknięta", body = String)
    )
)]
pub(crate) async fn close(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    if let Err(response) = fundraiser_owner(&state.database, &user, id).await {
        return response;
    }
    match state.database.close_fundraiser(id).await {
        Ok(fundraiser) => Json(fundraiser).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/fundraiser/{id}/payments",
    tag = "Zbiórki",
    summary = "Lista wpłat",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki")
    ),
    responses(
        (status = 200, description = "Lista wpłat", body = Vec<PaymentView>),
        (status = 403, description = "Brak dostępu do zbiórki", body = String),
        (status = 404, description = "Nie znaleziono zbiórki", body = String)
    )
)]
pub(crate) async fn list_payments(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    if let Err(response) = fundraiser_access(&state.database, &user, id).await {
        return response;
    }
    let payments = match state.database.list_payments(id).await {
        Ok(payments) => payments,
        Err(err) => return db_error(err),
    };
    match payment_views(&state.database, payments).await {
        Ok(views) => Json(views).into_response(),
        Err(response) => response,
    }
}


#[utoipa::path(
    get,
    path = "/fundraiser/{id}/deposits",
    tag = "Zbiórki",
    summary = "Historia zasileń zbiórki",
    description = "Zwraca wpłaty Skarbnika/autora na konto zbiórki (nie wpłaty rodziców i nie wypłaty).",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki")
    ),
    responses(
        (status = 200, description = "Lista zasileń", body = Vec<DBFundraiserDeposit>),
        (status = 403, description = "Brak dostępu do zbiórki", body = String),
        (status = 404, description = "Nie znaleziono zbiórki", body = String)
    )
)]
pub(crate) async fn list_deposits(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    if let Err(response) = fundraiser_access(&state.database, &user, id).await {
        return response;
    }
    match state.database.list_deposits(id).await {
        Ok(deposits) => Json(deposits).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/fundraiser/{id}/invoices",
    tag = "Zbiórki",
    summary = "Dodanie faktury",
    description = "Dodaje fakturę/rachunek do zbiórki. Załącznik przekazywany jest jako tekst Base64.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki")
    ),
    request_body = NewInvoice,
    responses(
        (status = 201, description = "Faktura została dodana", body = DBFundraiserInvoice),
        (status = 400, description = "Niepoprawne dane faktury", body = String),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono zbiórki", body = String),
        (status = 413, description = "Załącznik jest za duży", body = String)
    )
)]
pub(crate) async fn add_invoice(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
    Json(params): Json<NewInvoice>,
) -> Response {
    if let Err(response) = fundraiser_owner(&state.database, &user, id).await {
        return response;
    }
    if params.title.trim().len() < 2 || params.amount < 0 {
        return error(StatusCode::BAD_REQUEST, "Niepoprawne dane faktury");
    }

    let file = match params.file.as_deref().map(decode_base64) {
        Some(Ok(bytes)) => Some(bytes),
        Some(Err(response)) => return response,
        None => None,
    };

    match state
        .database
        .add_invoice(
            id,
            user.id,
            params.title.trim(),
            params.amount,
            params.file_name.as_deref(),
            file.as_deref(),
        )
        .await
    {
        Ok(invoice) => (StatusCode::CREATED, Json(invoice)).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/fundraiser/{id}/invoices",
    tag = "Zbiórki",
    summary = "Lista faktur",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki")
    ),
    responses(
        (status = 200, description = "Lista faktur", body = Vec<DBFundraiserInvoice>),
        (status = 403, description = "Brak dostępu do zbiórki", body = String),
        (status = 404, description = "Nie znaleziono zbiórki", body = String)
    )
)]
pub(crate) async fn list_invoices(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    if let Err(response) = fundraiser_access(&state.database, &user, id).await {
        return response;
    }
    match state.database.list_invoices(id).await {
        Ok(invoices) => Json(invoices).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/fundraiser/{id}/invoices/{invoice_id}",
    tag = "Zbiórki",
    summary = "Szczegóły faktury",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki"),
        ("invoice_id" = i64, Path, description = "Identyfikator faktury")
    ),
    responses(
        (status = 200, description = "Dane faktury", body = DBFundraiserInvoice),
        (status = 403, description = "Brak dostępu do zbiórki", body = String),
        (status = 404, description = "Nie znaleziono faktury", body = String)
    )
)]
pub(crate) async fn get_invoice(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path((id, invoice_id)): Path<(i64, i64)>,
) -> Response {
    if let Err(response) = fundraiser_access(&state.database, &user, id).await {
        return response;
    }
    match state.database.get_invoice(invoice_id).await {
        Ok(invoice) if invoice.fundraiser_id == id => Json(invoice).into_response(),
        Ok(_) => error(StatusCode::NOT_FOUND, "Nie znaleziono faktury"),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    delete,
    path = "/fundraiser/{id}/invoices/{invoice_id}",
    tag = "Zbiórki",
    summary = "Usunięcie faktury",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki"),
        ("invoice_id" = i64, Path, description = "Identyfikator faktury")
    ),
    responses(
        (status = 204, description = "Faktura została usunięta"),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono faktury", body = String)
    )
)]
pub(crate) async fn delete_invoice(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path((id, invoice_id)): Path<(i64, i64)>,
) -> Response {
    if let Err(response) = fundraiser_owner(&state.database, &user, id).await {
        return response;
    }
    match state.database.delete_invoice(id, invoice_id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/fundraiser/{id}/invoices/{invoice_id}/file",
    tag = "Zbiórki",
    summary = "Pobranie pliku faktury",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki"),
        ("invoice_id" = i64, Path, description = "Identyfikator faktury")
    ),
    responses(
        (status = 200, description = "Plik faktury", body = Vec<u8>, content_type = "application/octet-stream"),
        (status = 403, description = "Brak dostępu do zbiórki", body = String),
        (status = 404, description = "Nie znaleziono faktury lub pliku", body = String)
    )
)]
pub(crate) async fn invoice_file(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path((id, invoice_id)): Path<(i64, i64)>,
) -> Response {
    if let Err(response) = fundraiser_access(&state.database, &user, id).await {
        return response;
    }
    match state.database.get_invoice(invoice_id).await {
        Ok(invoice) if invoice.fundraiser_id == id => match (&invoice.file, &invoice.file_name) {
            (Some(file), name) => {
                let disposition = format!(
                    "attachment; filename=\"{}\"",
                    name.as_deref().unwrap_or("faktura")
                );
                (
                    [
                        (header::CONTENT_TYPE, "application/octet-stream".to_string()),
                        (header::CONTENT_DISPOSITION, disposition),
                    ],
                    file.clone(),
                )
                    .into_response()
            }
            _ => StatusCode::NOT_FOUND.into_response(),
        },
        Ok(_) => error(StatusCode::NOT_FOUND, "Nie znaleziono faktury"),
        Err(err) => db_error(err),
    }
}

fn validate_fundraiser_fields(
    title: &str,
    goal: &str,
    amount_per_child: Money,
    starts_at: i64,
    ends_at: i64,
) -> Result<(), Response> {
    if !(2..128).contains(&title.trim().len()) {
        return Err(error(StatusCode::BAD_REQUEST, "Niepoprawny tytuł zbiórki"));
    }
    if !(2..512).contains(&goal.trim().len()) {
        return Err(error(StatusCode::BAD_REQUEST, "Niepoprawny cel zbiórki"));
    }
    if amount_per_child <= 0 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Kwota na dziecko musi być dodatnia",
        ));
    }
    if ends_at < starts_at {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Data zakończenia jest przed datą rozpoczęcia",
        ));
    }
    Ok(())
}

fn decode_base64(input: &str) -> Result<Vec<u8>, Response> {
    let data = input
        .split_once(',')
        .filter(|(prefix, _)| prefix.starts_with("data:"))
        .map(|(_, data)| data)
        .unwrap_or(input);

    let bytes = STANDARD
        .decode(data.trim())
        .map_err(|_| error(StatusCode::BAD_REQUEST, "Niepoprawne dane binarne (Base64)"))?;

    if bytes.len() > MAX_FILE_BYTES {
        return Err(error(StatusCode::PAYLOAD_TOO_LARGE, "Plik jest za duży"));
    }
    Ok(bytes)
}

async fn payment_views(
    database: &DatabaseConnection,
    payments: Vec<DBFundraiserPayment>,
) -> Result<Vec<PaymentView>, Response> {
    let mut views = Vec::with_capacity(payments.len());
    for payment in payments {
        let child = database
            .get_user(payment.child_id)
            .await
            .map_err(db_error)?;
        let payer = database
            .get_user(payment.payer_id)
            .await
            .map_err(db_error)?;
        views.push(PaymentView {
            id: payment.id,
            child_id: payment.child_id,
            child_name: child.full_name(),
            payer_id: payment.payer_id,
            payer_name: payer.full_name(),
            amount: payment.amount,
            refunded: payment.refunded,
            created_at: payment.created_at,
        });
    }
    Ok(views)
}

pub(crate) async fn build_details(
    database: &DatabaseConnection,
    fundraiser: DBFundraiser,
    class: DBClass,
    viewer_id: i64,
) -> Result<FundraiserDetails, Response> {
    let account = database
        .fundraiser_account(fundraiser.id)
        .await
        .map_err(db_error)?;
    let payments = database
        .list_payments(fundraiser.id)
        .await
        .map_err(db_error)?;
    let withdrawals = database
        .list_withdrawals(fundraiser.id)
        .await
        .map_err(db_error)?;
    let deposits = database
        .list_deposits(fundraiser.id)
        .await
        .map_err(db_error)?;
    let invoices = database
        .list_invoices(fundraiser.id)
        .await
        .map_err(db_error)?;
    let children = database
        .list_class_children(fundraiser.class_id, true)
        .await
        .map_err(db_error)?;

    let payment_views = payment_views(database, payments).await?;

    let mut progress = Vec::with_capacity(children.len());
    let mut total_paid = 0;
    let mut total_collected = 0;
    let mut fully_paid = 0;

    for child in &children {
        let paid = database
            .paid_for_child(fundraiser.id, child.id)
            .await
            .map_err(db_error)?;
        let collected = database
            .collected_for_child(fundraiser.id, child.id)
            .await
            .map_err(db_error)?;
        total_paid += paid;
        total_collected += collected;
        if paid >= fundraiser.amount_per_child {
            fully_paid += 1;
        }
        progress.push(ChildProgress {
            child_id: child.id,
            child_name: child.full_name(),
            paid,
            collected,
            remaining: (fundraiser.amount_per_child - paid).max(0),
            fully_paid: paid >= fundraiser.amount_per_child,
        });
    }

    let my_children = progress
        .iter()
        .filter(|entry| {
            children
                .iter()
                .any(|child| child.id == entry.child_id && child.parent == Some(viewer_id))
        })
        .cloned()
        .collect();

    Ok(FundraiserDetails {
        expected_total: fundraiser.amount_per_child * children.len() as Money,
        total_paid,
        total_collected,
        fully_paid_children: fully_paid,
        children_count: children.len(),
        balance: account.balance,
        total_withdrawn: withdrawals.iter().map(|w| w.amount).sum(),
        fundraiser,
        account,
        class,
        payments: payment_views,
        deposits,
        withdrawals,
        invoices,
        children: progress,
        my_children,
    })
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct NewFundraiser {
    
    pub class_id: i64,
    
    pub title: String,
    
    pub goal: String,
    
    #[serde(default)]
    pub description: Option<String>,
    
    #[serde(default)]
    pub logo: Option<String>,
    
    pub amount_per_child: Money,
    
    pub starts_at: i64,
    
    pub ends_at: i64,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct UpdateFundraiser {
    
    #[serde(default)]
    pub title: Option<String>,
    
    #[serde(default)]
    pub goal: Option<String>,
    
    #[serde(default)]
    pub description: Option<String>,
    
    #[serde(default)]
    pub logo: Option<String>,
    
    #[serde(default)]
    pub amount_per_child: Option<Money>,
    
    #[serde(default)]
    pub starts_at: Option<i64>,
    
    #[serde(default)]
    pub ends_at: Option<i64>,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct ListFundraisers {
    
    #[serde(default)]
    pub class_id: Option<i64>,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct PayRequest {
    
    pub child_id: i64,
    
    #[serde(default)]
    pub amount: Option<Money>,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct FundraiserDepositRequest {
    
    pub amount: Money,
    
    #[serde(default)]
    pub from_iban: Option<String>,
    
    #[serde(default)]
    pub title: Option<String>,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct WithdrawRequest {
    
    pub amount: Money,
    
    #[serde(default)]
    pub to_iban: Option<String>,
    
    #[serde(default)]
    pub title: Option<String>,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct NewInvoice {
    
    pub title: String,
    
    pub amount: Money,
    
    #[serde(default)]
    pub file_name: Option<String>,
    
    #[serde(default)]
    pub file: Option<String>,
}


#[derive(Serialize, ToSchema)]
pub(crate) struct DepositResponse {
    
    pub deposit_id: i64,
    
    pub transfer_id: Option<i64>,
}


#[derive(Serialize, ToSchema)]
pub(crate) struct PayResponse {
    
    pub payment: DBFundraiserPayment,
    
    pub paid: Money,
    
    pub amount_per_child: Money,
}


#[derive(Clone, Serialize, ToSchema)]
pub(crate) struct ChildProgress {
    
    pub child_id: i64,
    
    pub child_name: String,
    
    pub paid: Money,
    
    pub collected: Money,
    
    pub remaining: Money,
    
    pub fully_paid: bool,
}


#[derive(Serialize, ToSchema)]
pub(crate) struct PaymentView {
    
    pub id: i64,
    
    pub child_id: i64,
    
    pub child_name: String,
    
    pub payer_id: i64,
    
    pub payer_name: String,
    
    pub amount: Money,
    
    pub refunded: bool,
    
    pub created_at: i64,
}


#[derive(Serialize, ToSchema)]
pub(crate) struct FundraiserDetails {
    
    pub fundraiser: DBFundraiser,
    
    pub account: schoolmoney_db::structs::DBAccount,
    
    pub class: DBClass,
    
    pub payments: Vec<PaymentView>,
    
    pub deposits: Vec<DBFundraiserDeposit>,
    
    pub withdrawals: Vec<DBFundraiserWithdrawal>,
    
    pub invoices: Vec<DBFundraiserInvoice>,
    
    pub children: Vec<ChildProgress>,
    
    pub my_children: Vec<ChildProgress>,
    
    pub expected_total: Money,
    
    pub total_paid: Money,
    
    pub total_collected: Money,
    
    pub total_withdrawn: Money,
    
    pub balance: Money,
    
    pub children_count: usize,
    
    pub fully_paid_children: usize,
}
