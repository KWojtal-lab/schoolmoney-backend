




use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};


#[derive(OpenApi)]
#[openapi(
    info(
        title = "SchoolMoney API",
        version = "0.1.0",
        description = "Backend aplikacji **SchoolMoney** do zarządzania zbiórkami pieniędzy \
            w klasach szkolnych.\n\n\
            ## Informacje ogólne\n\n\
            * Wszystkie kwoty wyrażone są w **groszach** (`INTEGER`).\n\
            * Daty przekazywane są jako **znaczniki czasu Uniksa** (sekundy).\n\
            * Autoryzacja odbywa się nagłówkiem `Authorization: Bearer <token>`; \
            token zwracają endpointy rejestracji i logowania.\n\
            * Odpowiedzi błędów zwracane są jako tekst z czytelnym komunikatem.\n\n\
            ## Role\n\n\
            * `parent` – rodzic, zarządza swoimi dziećmi i wpłatami,\n\
            * `treasurer` – Skarbnik klasy, tworzy klasy i zbiórki,\n\
            * `admin` – administrator systemu (blokady, raporty, czat).\n",
        contact(
            name = "SchoolMoney",
            email = "admin@schoolmoney.local"
        ),
        license(name = "Projekt akademicki")
    ),
    servers(
        (url = "/", description = "Bieżący serwer")
    ),
    tags(
        (name = "System", description = "Informacje o API"),
        (name = "Użytkownicy", description = "Rejestracja, logowanie, profil i zarządzanie dziećmi"),
        (name = "Klasy", description = "Klasy, kody dostępu, zaproszenia i przypisywanie dzieci"),
        (name = "Zbiórki", description = "Tworzenie i prowadzenie zbiórek, wpłaty, wypłaty i faktury"),
        (name = "Rachunki", description = "Wirtualne konta bankowe, przelewy i wpłaty"),
        (name = "Raporty", description = "Raporty finansowe zbiórki, dziecka i klasy"),
        (name = "Czat", description = "Czat klasowy oraz wiadomości prywatne"),
        (name = "Administracja", description = "Panel administratora systemu")
    ),
    paths(
        
        crate::info_route,
        
        crate::user::register_user,
        crate::user::login_user,
        crate::user::get_current_user,
        crate::user::update_current_user,
        crate::user::delete_current_user,
        crate::user::change_password,
        crate::user::get_avatar,
        crate::user::set_avatar,
        crate::user::list_children,
        crate::user::get_child,
        crate::user::add_child,
        crate::user::update_child,
        crate::user::delete_child,
        crate::user::get_child_avatar,
        crate::user::set_child_avatar,
        
        crate::class::create_class,
        crate::class::list_classes,
        crate::class::class_details,
        crate::class::update_class,
        crate::class::delete_class,
        crate::class::get_code,
        crate::class::regenerate_code,
        crate::class::list_children,
        crate::class::add_member,
        crate::class::remove_child,
        crate::class::approve_child,
        crate::class::reject_child,
        crate::class::create_invite,
        crate::class::list_invites,
        crate::class::delete_invite,
        crate::class::list_parents,
        crate::class::search_parents,
        crate::class::join_class,
        
        crate::fundraiser::create_fundraiser,
        crate::fundraiser::list_fundraisers,
        crate::fundraiser::fundraiser_details,
        crate::fundraiser::update_fundraiser,
        crate::fundraiser::delete_fundraiser,
        crate::fundraiser::get_logo,
        crate::fundraiser::set_logo,
        crate::fundraiser::pay,
        crate::fundraiser::deposit,
        crate::fundraiser::withdraw,
        crate::fundraiser::close,
        crate::fundraiser::list_payments,
        crate::fundraiser::list_deposits,
        crate::fundraiser::add_invoice,
        crate::fundraiser::list_invoices,
        crate::fundraiser::get_invoice,
        crate::fundraiser::delete_invoice,
        crate::fundraiser::invoice_file,
        
        crate::finance::list_accounts,
        crate::finance::account_details,
        crate::finance::list_transfers,
        crate::finance::wallet_history,
        crate::finance::transfer,
        crate::finance::deposit,
        
        crate::report::fundraiser_report,
        crate::report::child_report,
        crate::report::class_report,
        
        crate::chat::class_messages,
        crate::chat::send_class_message,
        crate::chat::direct_messages,
        crate::chat::send_direct_message,
        crate::chat::mark_read,
        
        crate::admin::list_users,
        crate::admin::list_treasurers,
        crate::admin::block_user,
        crate::admin::unblock_user,
        crate::admin::set_role,
        crate::admin::list_classes,
        crate::admin::block_class,
        crate::admin::unblock_class,
        crate::admin::list_fundraisers,
        crate::admin::block_fundraiser,
        crate::admin::unblock_fundraiser,
        crate::admin::list_external,
        crate::admin::create_external,
        crate::admin::system_report
    ),
    modifiers(&SecurityAddon)
)]
pub struct ApiDoc;


struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "bearer_auth",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .bearer_format("JWT")
                        .description(Some(
                            "Token JWT zwracany przez `POST /user` oraz `POST /user/login`.",
                        ))
                        .build(),
                ),
            );
        }
    }
}
