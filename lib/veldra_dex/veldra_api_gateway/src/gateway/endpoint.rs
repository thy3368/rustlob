pub trait Endpoint {
    fn routes(self) -> axum::Router;
}
