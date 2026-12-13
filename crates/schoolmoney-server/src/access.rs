use crate::{APIState, db_error, error, forbidden, unauthorized};
use axum::extract::FromRequestParts;
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use schoolmoney_db::DatabaseConnection;
use schoolmoney_db::structs::{DBClass, DBFundraiser, DBUser};


pub struct AuthUser(pub DBUser);


pub struct AdminUser(pub DBUser);

async fn user_from_token(parts: &mut Parts, state: &APIState) -> Result<DBUser, Response> {
    let token = parts
        .headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or_else(unauthorized)?;

    let claims = state
        .jwt_manager
        .validate_token(token)
        .map_err(|err| error(StatusCode::UNAUTHORIZED, err.text()))?;

    let user = state
        .database
        .get_user(claims.user_id)
        .await
        .map_err(db_error)?;

    if user.blocked {
        return Err(error(StatusCode::FORBIDDEN, "Konto zostało zablokowane"));
    }

    Ok(user)
}

impl FromRequestParts<APIState> for AuthUser {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &APIState,
    ) -> Result<Self, Self::Rejection> {
        Ok(AuthUser(user_from_token(parts, state).await?))
    }
}

impl FromRequestParts<APIState> for AdminUser {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &APIState,
    ) -> Result<Self, Self::Rejection> {
        let user = user_from_token(parts, state).await?;
        if !user.is_admin() {
            return Err(forbidden());
        }
        Ok(AdminUser(user))
    }
}

impl IntoResponse for AuthUser {
    fn into_response(self) -> Response {
        axum::Json(self.0).into_response()
    }
}


pub(crate) async fn class_access(
    database: &DatabaseConnection,
    user: &DBUser,
    class_id: i64,
) -> Result<DBClass, Response> {
    let class = database.get_class(class_id).await.map_err(db_error)?;

    if user.is_admin() {
        return Ok(class);
    }
    if class.blocked {
        return Err(forbidden());
    }
    if database
        .is_class_member(class_id, user.id)
        .await
        .map_err(db_error)?
    {
        return Ok(class);
    }
    Err(forbidden())
}


pub(crate) async fn class_owner(
    database: &DatabaseConnection,
    user: &DBUser,
    class_id: i64,
) -> Result<DBClass, Response> {
    let class = database.get_class(class_id).await.map_err(db_error)?;
    if user.is_admin() || class.treasurer_id == user.id {
        return Ok(class);
    }
    Err(forbidden())
}


pub(crate) async fn fundraiser_access(
    database: &DatabaseConnection,
    user: &DBUser,
    fundraiser_id: i64,
) -> Result<(DBFundraiser, DBClass), Response> {
    let fundraiser = database
        .get_fundraiser(fundraiser_id)
        .await
        .map_err(db_error)?;

    if user.is_admin() {
        let class = database
            .get_class(fundraiser.class_id)
            .await
            .map_err(db_error)?;
        return Ok((fundraiser, class));
    }
    if fundraiser.blocked {
        return Err(forbidden());
    }

    let class = class_access(database, user, fundraiser.class_id).await?;
    Ok((fundraiser, class))
}


pub(crate) async fn fundraiser_owner(
    database: &DatabaseConnection,
    user: &DBUser,
    fundraiser_id: i64,
) -> Result<(DBFundraiser, DBClass), Response> {
    let (fundraiser, class) = fundraiser_access(database, user, fundraiser_id).await?;
    if user.is_admin() || fundraiser.author_id == user.id {
        return Ok((fundraiser, class));
    }
    Err(forbidden())
}


pub(crate) async fn own_child(
    database: &DatabaseConnection,
    user: &DBUser,
    child_id: i64,
) -> Result<DBUser, Response> {
    let child = database.get_user(child_id).await.map_err(db_error)?;
    if child.parent == Some(user.id) || user.is_admin() {
        return Ok(child);
    }
    Err(forbidden())
}
