//! Prints the API description the app's types are generated from.

use utoipa::OpenApi;

fn main() {
    println!(
        "{}",
        server::ApiDoc::openapi()
            .to_pretty_json()
            .expect("plain data serializes")
    );
}
