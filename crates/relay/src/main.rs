#[tokio::main]
async fn main() {
    relay::run_service(std::env::args().skip(1)).await;
}
