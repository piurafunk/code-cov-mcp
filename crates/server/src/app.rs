use laravel::Application;
use laravel::foundation::ApplicationBuilder;

use crate::routes;

/// Wire the application: routing only, because there is no database,
/// session store, or queue behind this server.
pub fn configure() -> ApplicationBuilder {
    Application::configure().with_routing(|routing, _| {
        routing.api(routes::api::routes).health("/up");
    })
}
