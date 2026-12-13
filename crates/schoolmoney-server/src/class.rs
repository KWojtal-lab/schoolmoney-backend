use crate::access::{AuthUser, class_access, class_owner};
use crate::{APIState, db_error, error, forbidden};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use schoolmoney_db::class_status;
use schoolmoney_db::structs::{DBClass, DBClassInvite, DBUser};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub fn class() -> axum::Router<APIState> {
    axum::Router::new()
        .route("/", post(create_class).get(list_classes))
        .route(
            "/{id}",
            get(class_details).put(update_class).delete(delete_class),
        )
        .route("/{id}/code", get(get_code).post(regenerate_code))
        .route("/{id}/children", get(list_children).post(add_member))
        .route("/{id}/children/{child_id}", delete(remove_child))
        .route("/{id}/children/{child_id}/approve", post(approve_child))
        .route("/{id}/children/{child_id}/reject", post(reject_child))
        .route("/{id}/invites", get(list_invites).post(create_invite))
        .route("/{id}/invites/{invite_id}", delete(delete_invite))
        .route("/{id}/parents", get(list_parents))
        .route("/{id}/search-parents", get(search_parents))
        .route("/join", post(join_class))
}


#[utoipa::path(
    post,
    path = "/class",
    tag = "Klasy",
    summary = "Utworzenie klasy",
    description = "Tworzy nową klasę i przypisuje jej twórcę jako Skarbnika. \
        Jeśli szkoła o podanej nazwie nie istnieje, zostaje utworzona.",
    security(("bearer_auth" = [])),
    request_body = NewClass,
    responses(
        (status = 400, description = "Niepoprawna nazwa klasy lub szkoły", body = String),
        (status = 401, description = "Brak lub niepoprawny token", body = String),
        (status = 403, description = "Użytkownik nie jest osobą dorosłą", body = String),
        (status = 201, description = "Klasa została utworzona", body = DBClass)
    )
)]
pub(crate) async fn create_class(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Json(params): Json<NewClass>,
) -> Response {
    if !(2..64).contains(&params.name.trim().len()) {
        return error(StatusCode::BAD_REQUEST, "Niepoprawna nazwa klasy");
    }
    if !(2..128).contains(&params.school_name.trim().len()) {
        return error(StatusCode::BAD_REQUEST, "Niepoprawna nazwa szkoły");
    }
    if !user.is_adult() {
        return forbidden();
    }

    let school_id = match state
        .database
        .find_or_create_school(
            params.school_name.trim(),
            params.school_city.as_deref().map(str::trim),
            params.school_address.as_deref().map(str::trim),
        )
        .await
    {
        Ok(id) => id,
        Err(err) => return db_error(err),
    };

    match state
        .database
        .create_class(params.name.trim(), school_id, user.id)
        .await
    {
        Ok(class) => (StatusCode::CREATED, Json(class)).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/class",
    tag = "Klasy",
    summary = "Lista klas użytkownika",
    description = "Zwraca klasy, w których użytkownik jest Skarbnikiem, oraz klasy jego dzieci.",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Lista klas", body = Vec<DBClass>),
        (status = 401, description = "Brak lub niepoprawny token", body = String)
    )
)]
pub(crate) async fn list_classes(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
) -> Response {
    match state.database.list_classes_for_user(user.id).await {
        Ok(classes) => Json(classes).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/class/{id}",
    tag = "Klasy",
    summary = "Szczegóły klasy",
    description = "Zwraca klasę wraz z danymi szkoły, Skarbnikiem i listą dzieci.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy")
    ),
    responses(
        (status = 200, description = "Szczegóły klasy", body = ClassDetails),
        (status = 403, description = "Brak dostępu do klasy", body = String),
        (status = 404, description = "Nie znaleziono klasy", body = String)
    )
)]
pub(crate) async fn class_details(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    let class = match class_access(&state.database, &user, id).await {
        Ok(class) => class,
        Err(response) => return response,
    };

    let school = state.database.get_school(class.school_id).await;
    let treasurer = state.database.get_user(class.treasurer_id).await;
    let children = state.database.list_class_children(id, false).await;

    match (school, treasurer, children) {
        (Ok(school), Ok(treasurer), Ok(children)) => Json(ClassDetails {
            class,
            school,
            treasurer,
            children,
        })
        .into_response(),
        (Err(err), _, _) | (_, Err(err), _) | (_, _, Err(err)) => db_error(err),
    }
}


#[utoipa::path(
    put,
    path = "/class/{id}",
    tag = "Klasy",
    summary = "Zmiana nazwy klasy",
    description = "Dostępne wyłącznie dla Skarbnika klasy.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy")
    ),
    request_body = UpdateClass,
    responses(
        (status = 200, description = "Zaktualizowana klasa", body = DBClass),
        (status = 400, description = "Brak lub niepoprawna nazwa klasy", body = String),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono klasy", body = String)
    )
)]
pub(crate) async fn update_class(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
    Json(params): Json<UpdateClass>,
) -> Response {
    if let Err(response) = class_owner(&state.database, &user, id).await {
        return response;
    }
    let Some(name) = params.name else {
        return error(StatusCode::BAD_REQUEST, "Brak nazwy klasy");
    };
    if !(2..64).contains(&name.trim().len()) {
        return error(StatusCode::BAD_REQUEST, "Niepoprawna nazwa klasy");
    }

    match state.database.update_class_name(id, name.trim()).await {
        Ok(()) => match state.database.get_class(id).await {
            Ok(class) => Json(class).into_response(),
            Err(err) => db_error(err),
        },
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    delete,
    path = "/class/{id}",
    tag = "Klasy",
    summary = "Usunięcie klasy",
    description = "Dostępne wyłącznie dla Skarbnika klasy.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy")
    ),
    responses(
        (status = 204, description = "Klasa została usunięta"),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono klasy", body = String)
    )
)]
pub(crate) async fn delete_class(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    if let Err(response) = class_owner(&state.database, &user, id).await {
        return response;
    }
    match state.database.delete_class(id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/class/{id}/code",
    tag = "Klasy",
    summary = "Pobranie kodu dostępu",
    description = "Zwraca aktualny kod dostępu do klasy. Dostępne wyłącznie dla Skarbnika.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy")
    ),
    responses(
        (status = 200, description = "Kod dostępu", body = AccessCodeResponse),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono klasy", body = String)
    )
)]
pub(crate) async fn get_code(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    match class_owner(&state.database, &user, id).await {
        Ok(class) => Json(AccessCodeResponse {
            access_code: class.access_code,
        })
        .into_response(),
        Err(response) => response,
    }
}


#[utoipa::path(
    post,
    path = "/class/{id}/code",
    tag = "Klasy",
    summary = "Wygenerowanie nowego kodu dostępu",
    description = "Unieważnia dotychczasowy kod i zwraca nowy. Dostępne wyłącznie dla Skarbnika.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy")
    ),
    responses(
        (status = 200, description = "Nowy kod dostępu", body = AccessCodeResponse),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono klasy", body = String)
    )
)]
pub(crate) async fn regenerate_code(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    if let Err(response) = class_owner(&state.database, &user, id).await {
        return response;
    }
    match state.database.regenerate_access_code(id).await {
        Ok(code) => Json(AccessCodeResponse { access_code: code }).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/class/{id}/children",
    tag = "Klasy",
    summary = "Lista dzieci w klasie",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy")
    ),
    responses(
        (status = 200, description = "Lista dzieci", body = Vec<DBUser>),
        (status = 403, description = "Brak dostępu do klasy", body = String),
        (status = 404, description = "Nie znaleziono klasy", body = String)
    )
)]
pub(crate) async fn list_children(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    if let Err(response) = class_access(&state.database, &user, id).await {
        return response;
    }
    match state.database.list_class_children(id, false).await {
        Ok(children) => Json(children).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/class/{id}/children",
    tag = "Klasy",
    summary = "Dodanie dziecka do klasy",
    description = "Skarbnik dodaje dziecko innego rodzica do klasy na podstawie adresu email rodzica. \
        Dziecko otrzymuje status `active`. Dostępne wyłącznie dla Skarbnika.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy")
    ),
    request_body = AddMember,
    responses(
        (status = 201, description = "Dziecko zostało dodane", body = DBUser),
        (status = 400, description = "Dziecko nie należy do wskazanego rodzica", body = String),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono klasy, rodzica lub dziecka", body = String),
        (status = 409, description = "Dziecko jest już przypisane do klasy", body = String)
    )
)]
pub(crate) async fn add_member(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
    Json(params): Json<AddMember>,
) -> Response {
    if let Err(response) = class_owner(&state.database, &user, id).await {
        return response;
    }
    if let Err(response) = class_access(&state.database, &user, id).await {
        return response;
    }

    let parent = match state.database.get_user_by_email(params.email.trim()).await {
        Ok(parent) => parent,
        Err(err) => return db_error(err),
    };

    let child = match state.database.get_user(params.child_id).await {
        Ok(child) => child,
        Err(err) => return db_error(err),
    };
    if child.parent != Some(parent.id) {
        return error(
            StatusCode::BAD_REQUEST,
            "Wskazane dziecko nie należy do tego rodzica",
        );
    }
    if child.class_id.is_some() {
        return error(StatusCode::CONFLICT, "Dziecko jest już przypisane do klasy");
    }

    match state
        .database
        .assign_child_to_class(child.id, id, class_status::ACTIVE)
        .await
    {
        Ok(()) => match state.database.get_user(child.id).await {
            Ok(child) => (StatusCode::CREATED, Json(child)).into_response(),
            Err(err) => db_error(err),
        },
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    delete,
    path = "/class/{id}/children/{child_id}",
    tag = "Klasy",
    summary = "Usunięcie dziecka z klasy",
    description = "Może wykonać Skarbnik klasy, rodzic dziecka lub administrator.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy"),
        ("child_id" = i64, Path, description = "Identyfikator dziecka")
    ),
    responses(
        (status = 204, description = "Dziecko zostało usunięte z klasy"),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Dziecko nie należy do tej klasy", body = String)
    )
)]
pub(crate) async fn remove_child(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path((id, child_id)): Path<(i64, i64)>,
) -> Response {
    if let Err(response) = class_access(&state.database, &user, id).await {
        return response;
    }

    let is_owner = state
        .database
        .is_treasurer_of(id, user.id)
        .await
        .unwrap_or(false);

    let child = match state.database.get_user(child_id).await {
        Ok(child) => child,
        Err(err) => return db_error(err),
    };
    if child.class_id != Some(id) {
        return error(StatusCode::NOT_FOUND, "Dziecko nie należy do tej klasy");
    }
    if !is_owner && child.parent != Some(user.id) && !user.is_admin() {
        return forbidden();
    }

    match state.database.detach_child_from_class(child_id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/class/{id}/children/{child_id}/approve",
    tag = "Klasy",
    summary = "Zatwierdzenie dziecka",
    description = "Zmienia status przypisania dziecka z `pending` na `active`. Dostępne wyłącznie dla Skarbnika.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy"),
        ("child_id" = i64, Path, description = "Identyfikator dziecka")
    ),
    responses(
        (status = 204, description = "Dziecko zostało zatwierdzone"),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono klasy lub dziecka", body = String)
    )
)]
pub(crate) async fn approve_child(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path((id, child_id)): Path<(i64, i64)>,
) -> Response {
    if let Err(response) = class_owner(&state.database, &user, id).await {
        return response;
    }
    match state.database.approve_child(id, child_id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/class/{id}/children/{child_id}/reject",
    tag = "Klasy",
    summary = "Odrzucenie dziecka",
    description = "Usuwa dziecko z klasy. Dostępne wyłącznie dla Skarbnika.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy"),
        ("child_id" = i64, Path, description = "Identyfikator dziecka")
    ),
    responses(
        (status = 204, description = "Dziecko zostało odrzucone"),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Dziecko nie należy do tej klasy", body = String)
    )
)]
pub(crate) async fn reject_child(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path((id, child_id)): Path<(i64, i64)>,
) -> Response {
    if let Err(response) = class_owner(&state.database, &user, id).await {
        return response;
    }
    let child = match state.database.get_user(child_id).await {
        Ok(child) => child,
        Err(err) => return db_error(err),
    };
    if child.class_id != Some(id) {
        return error(StatusCode::NOT_FOUND, "Dziecko nie należy do tej klasy");
    }
    match state.database.detach_child_from_class(child_id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/class/{id}/invites",
    tag = "Klasy",
    summary = "Utworzenie zaproszenia",
    description = "Tworzy zaproszenie do klasy. Opcjonalnie można podać adres email rodzica \
        oraz liczbę dni ważności (1–365). Dostępne wyłącznie dla Skarbnika.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy")
    ),
    request_body = NewInvite,
    responses(
        (status = 201, description = "Zaproszenie zostało utworzone", body = DBClassInvite),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono klasy", body = String)
    )
)]
pub(crate) async fn create_invite(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
    Json(params): Json<NewInvite>,
) -> Response {
    if let Err(response) = class_owner(&state.database, &user, id).await {
        return response;
    }
    let expires_at = params
        .expires_in_days
        .map(|days| schoolmoney_db::finance::now() + days.clamp(1, 365) * 86_400);

    match state
        .database
        .create_invite(id, user.id, params.email.as_deref(), expires_at)
        .await
    {
        Ok(invite) => (StatusCode::CREATED, Json(invite)).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/class/{id}/invites",
    tag = "Klasy",
    summary = "Lista zaproszeń",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy")
    ),
    responses(
        (status = 200, description = "Lista zaproszeń", body = Vec<DBClassInvite>),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono klasy", body = String)
    )
)]
pub(crate) async fn list_invites(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    if let Err(response) = class_owner(&state.database, &user, id).await {
        return response;
    }
    match state.database.list_invites(id).await {
        Ok(invites) => Json(invites).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    delete,
    path = "/class/{id}/invites/{invite_id}",
    tag = "Klasy",
    summary = "Usunięcie zaproszenia",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy"),
        ("invite_id" = i64, Path, description = "Identyfikator zaproszenia")
    ),
    responses(
        (status = 204, description = "Zaproszenie zostało usunięte"),
        (status = 403, description = "Brak uprawnień", body = String),
        (status = 404, description = "Nie znaleziono zaproszenia", body = String)
    )
)]
pub(crate) async fn delete_invite(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path((id, invite_id)): Path<(i64, i64)>,
) -> Response {
    if let Err(response) = class_owner(&state.database, &user, id).await {
        return response;
    }
    match state.database.delete_invite(id, invite_id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    get,
    path = "/class/{id}/parents",
    tag = "Klasy",
    summary = "Lista rodziców w klasie",
    description = "Zwraca unikalną listę rodziców dzieci należących do klasy (potrzebną m.in. do czatu).",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy")
    ),
    responses(
        (status = 200, description = "Lista rodziców", body = Vec<DBUser>),
        (status = 403, description = "Brak dostępu do klasy", body = String),
        (status = 404, description = "Nie znaleziono klasy", body = String)
    )
)]
pub(crate) async fn list_parents(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    if let Err(response) = class_access(&state.database, &user, id).await {
        return response;
    }

    let children = match state.database.list_class_children(id, true).await {
        Ok(children) => children,
        Err(err) => return db_error(err),
    };

    let mut parents: Vec<DBUser> = Vec::new();
    for child in children {
        let Some(parent_id) = child.parent else {
            continue;
        };
        if parents.iter().any(|parent| parent.id == parent_id) {
            continue;
        }
        if let Ok(parent) = state.database.get_user(parent_id).await {
            parents.push(parent);
        }
    }

    Json(parents).into_response()
}


#[utoipa::path(
    get,
    path = "/class/{id}/search-parents",
    tag = "Klasy",
    summary = "Wyszukiwanie rodziców",
    description = "Wyszukuje konta rodziców po fragmencie adresu email (minimum 3 znaki). \
        Dostępne wyłącznie dla Skarbnika.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy"),
        ("q" = Option<String>, Query, description = "Fragment adresu email (min. 3 znaki)")
    ),
    responses(
        (status = 200, description = "Znalezieni rodzice", body = Vec<DBUser>),
        (status = 400, description = "Zapytanie jest zbyt krótkie", body = String),
        (status = 403, description = "Brak uprawnień", body = String)
    )
)]
pub(crate) async fn search_parents(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
    Query(params): Query<SearchQuery>,
) -> Response {
    if let Err(response) = class_owner(&state.database, &user, id).await {
        return response;
    }
    let query = params.q.unwrap_or_default();
    if query.trim().len() < 3 {
        return error(
            StatusCode::BAD_REQUEST,
            "Podaj co najmniej 3 znaki adresu email",
        );
    }
    match state.database.search_parents(query.trim(), 20).await {
        Ok(parents) => Json(parents).into_response(),
        Err(err) => db_error(err),
    }
}


#[utoipa::path(
    post,
    path = "/class/join",
    tag = "Klasy",
    summary = "Dołączenie dziecka do klasy",
    description = "Przypisuje dziecko do klasy na podstawie kodu dostępu lub tokenu zaproszenia. \
        Dziecko otrzymuje status `pending` i wymaga zatwierdzenia przez Skarbnika. \
        Można wskazać istniejące dziecko (`child_id`) albo utworzyć nowe (`child`).",
    security(("bearer_auth" = [])),
    request_body = JoinClass,
    responses(
        (status = 201, description = "Dziecko zostało przypisane do klasy", body = DBUser),
        (status = 400, description = "Niepoprawne dane dziecka lub brak dziecka", body = String),
        (status = 404, description = "Nie znaleziono kodu klasy lub dziecka", body = String),
        (status = 409, description = "Dziecko jest już przypisane do klasy", body = String)
    )
)]
pub(crate) async fn join_class(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Json(params): Json<JoinClass>,
) -> Response {
    let class_id = match state.database.resolve_class_code(&params.code).await {
        Ok(class_id) => class_id,
        Err(err) => return db_error(err),
    };

    let child = match (params.child_id, params.child) {
        (Some(child_id), _) => {
            match crate::access::own_child(&state.database, &user, child_id).await {
                Ok(child) => child,
                Err(response) => return response,
            }
        }
        (None, Some(new_child)) => {
            if let Err(response) = crate::user::validate_child(
                &new_child.first_name,
                &new_child.last_name,
                new_child.date_of_birth,
            ) {
                return response;
            }
            match DBUser::insert_child(
                user.id,
                new_child.first_name.trim(),
                new_child.last_name.trim(),
                new_child.date_of_birth,
                &state.database,
            )
            .await
            {
                Ok(child) => child,
                Err(err) => return db_error(err),
            }
        }
        (None, None) => {
            return error(
                StatusCode::BAD_REQUEST,
                "Wymagane jest dziecko (child_id lub dane nowego dziecka)",
            );
        }
    };

    if child.class_id.is_some() {
        return error(StatusCode::CONFLICT, "Dziecko jest już przypisane do klasy");
    }

    match state
        .database
        .assign_child_to_class(child.id, class_id, class_status::PENDING)
        .await
    {
        Ok(()) => {
            let _ = state.database.mark_invite_used(&params.code, user.id).await;
            match state.database.get_user(child.id).await {
                Ok(child) => (StatusCode::CREATED, Json(child)).into_response(),
                Err(err) => db_error(err),
            }
        }
        Err(err) => db_error(err),
    }
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct NewClass {
    
    pub name: String,
    
    pub school_name: String,
    
    #[serde(default)]
    pub school_city: Option<String>,
    
    #[serde(default)]
    pub school_address: Option<String>,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct UpdateClass {
    
    #[serde(default)]
    pub name: Option<String>,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct NewInvite {
    
    #[serde(default)]
    pub email: Option<String>,
    
    #[serde(default)]
    pub expires_in_days: Option<i64>,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct SearchQuery {
    
    #[serde(default)]
    pub q: Option<String>,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct AddMember {
    
    pub email: String,
    
    pub child_id: i64,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct JoinClass {
    
    pub code: String,
    
    #[serde(default)]
    pub child_id: Option<i64>,
    
    #[serde(default)]
    pub child: Option<NewChildInput>,
}


#[derive(Deserialize, ToSchema)]
pub(crate) struct NewChildInput {
    
    pub first_name: String,
    
    pub last_name: String,
    
    pub date_of_birth: i64,
}


#[derive(Serialize, ToSchema)]
pub(crate) struct ClassDetails {
    
    pub class: DBClass,
    
    pub school: schoolmoney_db::structs::DBSchool,
    
    pub treasurer: DBUser,
    
    pub children: Vec<DBUser>,
}


#[derive(Serialize, ToSchema)]
pub(crate) struct AccessCodeResponse {
    
    pub access_code: String,
}
