use crate::access::{AuthUser, class_access, fundraiser_access};
use crate::{APIState, db_error, error};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use schoolmoney_db::Money;
use schoolmoney_db::structs::{DBClass, DBUser};
use serde::Serialize;
use utoipa::ToSchema;
pub fn report() -> axum::Router<APIState> {
    axum::Router::new()
        .route("/fundraiser/{id}", get(fundraiser_report))
        .route("/child/{id}", get(child_report))
        .route("/class/{id}", get(class_report))
}


#[utoipa::path(
    get,
    path = "/report/fundraiser/{id}",
    tag = "Raporty",
    summary = "Raport zbiórki",
    description = "Zwraca te same dane co szczegóły zbiórki, w formie raportu finansowego.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator zbiórki")
    ),
    responses(
        (status = 200, description = "Raport zbiórki", body = crate::fundraiser::FundraiserDetails),
        (status = 403, description = "Brak dostępu do zbiórki", body = String),
        (status = 404, description = "Nie znaleziono zbiórki", body = String)
    )
)]
pub(crate) async fn fundraiser_report(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    let (fundraiser, class) = match fundraiser_access(&state.database, &user, id).await {
        Ok(found) => found,
        Err(response) => return response,
    };

    match crate::fundraiser::build_details(&state.database, fundraiser, class, user.id).await {
        Ok(details) => Json(details).into_response(),
        Err(response) => response,
    }
}


#[utoipa::path(
    get,
    path = "/report/child/{id}",
    tag = "Raporty",
    summary = "Raport dziecka",
    description = "Zwraca listę zbiórek klasy dziecka wraz z wpłaconymi i oczekiwanymi kwotami. \
        Dostęp dla rodzica dziecka, Skarbnika klasy oraz administratora.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator dziecka")
    ),
    responses(
        (status = 200, description = "Raport dziecka", body = ChildReport),
        (status = 403, description = "Brak dostępu", body = String),
        (status = 404, description = "Nie znaleziono dziecka", body = String)
    )
)]
pub(crate) async fn child_report(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    let child = match state.database.get_user(id).await {
        Ok(child) => child,
        Err(err) => return db_error(err),
    };
    if child.role != schoolmoney_db::role::CHILD {
        return error(StatusCode::NOT_FOUND, "Nie znaleziono dziecka");
    }

    let Some(class_id) = child.class_id else {
        return Json(ChildReport {
            child,
            class: None,
            fundraisers: Vec::new(),
            total_paid: 0,
            total_expected: 0,
        })
        .into_response();
    };

    
    let is_parent = child.parent == Some(user.id);
    if !is_parent
        && !user.is_admin()
        && let Err(response) = class_access(&state.database, &user, class_id).await
    {
        return response;
    }

    let class = match state.database.get_class(class_id).await {
        Ok(class) => class,
        Err(err) => return db_error(err),
    };
    let fundraisers = match state.database.list_fundraisers_for_class(class_id).await {
        Ok(fundraisers) => fundraisers,
        Err(err) => return db_error(err),
    };

    let mut entries = Vec::with_capacity(fundraisers.len());
    let mut total_paid = 0;
    let mut total_expected = 0;

    for fundraiser in fundraisers {
        let paid = match state
            .database
            .collected_for_child(fundraiser.id, child.id)
            .await
        {
            Ok(paid) => paid,
            Err(err) => return db_error(err),
        };
        total_paid += paid;
        total_expected += fundraiser.amount_per_child;
        entries.push(ChildFundraiserEntry {
            fundraiser_id: fundraiser.id,
            title: fundraiser.title,
            status: fundraiser.status,
            amount_per_child: fundraiser.amount_per_child,
            paid,
            remaining: (fundraiser.amount_per_child - paid).max(0),
        });
    }

    Json(ChildReport {
        child,
        class: Some(class),
        fundraisers: entries,
        total_paid,
        total_expected,
    })
    .into_response()
}


#[utoipa::path(
    get,
    path = "/report/class/{id}",
    tag = "Raporty",
    summary = "Raport klasy",
    description = "Zbiorczy raport finansowy klasy ze wszystkimi zbiórkami i postępem dzieci.",
    security(("bearer_auth" = [])),
    params(
        ("id" = i64, Path, description = "Identyfikator klasy")
    ),
    responses(
        (status = 200, description = "Raport klasy", body = ClassReport),
        (status = 403, description = "Brak dostępu do klasy", body = String),
        (status = 404, description = "Nie znaleziono klasy", body = String)
    )
)]
pub(crate) async fn class_report(
    State(state): State<APIState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i64>,
) -> Response {
    let class = match class_access(&state.database, &user, id).await {
        Ok(class) => class,
        Err(response) => return response,
    };

    match build_class_report(&state, &class).await {
        Ok(report) => Json(report).into_response(),
        Err(response) => response,
    }
}

pub(crate) async fn build_class_report(
    state: &APIState,
    class: &DBClass,
) -> Result<ClassReport, Response> {
    let fundraisers = state
        .database
        .list_fundraisers_for_class(class.id)
        .await
        .map_err(db_error)?;
    let children = state
        .database
        .list_class_children(class.id, true)
        .await
        .map_err(db_error)?;

    let mut summaries = Vec::with_capacity(fundraisers.len());
    let mut total_paid = 0;
    let mut total_expected = 0;
    let mut total_withdrawn = 0;
    let mut total_balance = 0;
    let mut children_progress: Vec<ClassChildProgress> = children
        .iter()
        .map(|child| ClassChildProgress {
            child_id: child.id,
            child_name: child.full_name(),
            paid: 0,
            expected: 0,
            remaining: 0,
        })
        .collect();

    for fundraiser in &fundraisers {
        let account = match state.database.fundraiser_account(fundraiser.id).await {
            Ok(account) => account,
            Err(err) => return Err(db_error(err)),
        };
        let withdrawals = state
            .database
            .list_withdrawals(fundraiser.id)
            .await
            .map_err(db_error)?;
        let withdrawn: Money = withdrawals.iter().map(|entry| entry.amount).sum();

        let mut fundraiser_paid = 0;
        let mut fully_paid = 0;

        for (index, child) in children.iter().enumerate() {
            let paid = state
                .database
                .collected_for_child(fundraiser.id, child.id)
                .await
                .map_err(db_error)?;
            fundraiser_paid += paid;
            if paid >= fundraiser.amount_per_child {
                fully_paid += 1;
            }
            if let Some(progress) = children_progress.get_mut(index) {
                progress.paid += paid;
                progress.expected += fundraiser.amount_per_child;
                progress.remaining = (progress.expected - progress.paid).max(0);
            }
        }

        let expected = fundraiser.amount_per_child * children.len() as Money;
        total_paid += fundraiser_paid;
        total_expected += expected;
        total_withdrawn += withdrawn;
        total_balance += account.balance;

        summaries.push(FundraiserSummary {
            fundraiser_id: fundraiser.id,
            title: fundraiser.title.clone(),
            status: fundraiser.status.clone(),
            blocked: fundraiser.blocked,
            amount_per_child: fundraiser.amount_per_child,
            expected_total: expected,
            total_paid: fundraiser_paid,
            total_withdrawn: withdrawn,
            balance: account.balance,
            children_count: children.len(),
            fully_paid_children: fully_paid,
            iban: account.iban,
        });
    }

    Ok(ClassReport {
        class: class.clone(),
        children_count: children.len(),
        fundraisers: summaries,
        children: children_progress,
        total_paid,
        total_expected,
        total_withdrawn,
        total_balance,
    })
}


pub(crate) async fn build_system_report(state: &APIState) -> Result<SystemReport, Response> {
    let classes = state.database.list_all_classes().await.map_err(db_error)?;
    let users = state
        .database
        .list_users(None, None, 100_000, 0)
        .await
        .map_err(db_error)?;

    let mut class_reports = Vec::with_capacity(classes.len());
    for class in &classes {
        class_reports.push(build_class_report(state, class).await?);
    }

    let total_balance: Money = class_reports
        .iter()
        .map(|report| report.total_balance)
        .sum();
    let total_paid: Money = class_reports.iter().map(|report| report.total_paid).sum();
    let total_expected: Money = class_reports
        .iter()
        .map(|report| report.total_expected)
        .sum();

    Ok(SystemReport {
        users_count: users.len(),
        children_count: users.iter().filter(|user| !user.is_adult()).count(),
        classes_count: classes.len(),
        fundraisers_count: class_reports
            .iter()
            .map(|report| report.fundraisers.len())
            .sum(),
        total_paid,
        total_expected,
        total_balance,
        classes: class_reports,
    })
}


#[derive(Serialize, ToSchema)]
pub(crate) struct ChildReport {
    
    pub child: DBUser,
    
    pub class: Option<DBClass>,
    
    pub fundraisers: Vec<ChildFundraiserEntry>,
    
    pub total_paid: Money,
    
    pub total_expected: Money,
}


#[derive(Serialize, ToSchema)]
pub(crate) struct ChildFundraiserEntry {
    
    pub fundraiser_id: i64,
    
    pub title: String,
    
    pub status: String,
    
    pub amount_per_child: Money,
    
    pub paid: Money,
    
    pub remaining: Money,
}


#[derive(Serialize, ToSchema)]
pub(crate) struct ClassReport {
    
    pub class: DBClass,
    
    pub children_count: usize,
    
    pub fundraisers: Vec<FundraiserSummary>,
    
    pub children: Vec<ClassChildProgress>,
    
    pub total_paid: Money,
    
    pub total_expected: Money,
    
    pub total_withdrawn: Money,
    
    pub total_balance: Money,
}


#[derive(Serialize, ToSchema)]
pub(crate) struct FundraiserSummary {
    
    pub fundraiser_id: i64,
    
    pub title: String,
    
    pub status: String,
    
    pub blocked: bool,
    
    pub amount_per_child: Money,
    
    pub expected_total: Money,
    
    pub total_paid: Money,
    
    pub total_withdrawn: Money,
    
    pub balance: Money,
    
    pub children_count: usize,
    
    pub fully_paid_children: usize,
    
    pub iban: String,
}


#[derive(Serialize, ToSchema)]
pub(crate) struct ClassChildProgress {
    
    pub child_id: i64,
    
    pub child_name: String,
    
    pub paid: Money,
    
    pub expected: Money,
    
    pub remaining: Money,
}


#[derive(Serialize, ToSchema)]
pub(crate) struct SystemReport {
    
    pub users_count: usize,
    
    pub children_count: usize,
    
    pub classes_count: usize,
    
    pub fundraisers_count: usize,
    
    pub total_paid: Money,
    
    pub total_expected: Money,
    
    pub total_balance: Money,
    
    pub classes: Vec<ClassReport>,
}
