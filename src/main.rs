#[tokio::main]
async fn main() {
    env_logger::init();
    schoolmoney_server::start().await;
}
