use openapi_to_rust::config::{ServerHandlersSection, ServerSection};
use openapi_to_rust::{CodeGenerator, GeneratorConfig, SchemaAnalyzer};
use serde_json::json;
use std::process::Command;

/// `server.handlers.fallible` lets a trait method return its own error, which the
/// generated handler turns into the response.
#[test]
fn trait_methods_return_results_when_enabled() {
    let spec = json!({
        "openapi": "3.1.0",
        "info": { "title": "handler errors", "version": "1" },
        "paths": {
            "/items/{id}": { "get": {
                "operationId": "getItem",
                "tags": ["items"],
                "parameters": [
                    { "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }
                ],
                "responses": { "200": { "description": "the item", "content": {
                    "text/plain": { "schema": { "type": "string" } }
                }}}
            }},
            "/ping": { "get": {
                "operationId": "ping",
                "tags": ["health"],
                "responses": { "204": { "description": "ok" } }
            }}
        }
    });
    let temp = tempfile::TempDir::new().expect("temp crate");
    let output_dir = temp.path().join("src/generated");
    let config = GeneratorConfig {
        output_dir: output_dir.clone(),
        module_name: "handler_errors".into(),
        enable_async_client: false,
        tracing_enabled: false,
        server: Some(ServerSection {
            framework: "axum".into(),
            raw_response_operations: vec![],
            operations: vec!["getItem".into(), "ping".into()],
            prune_models: true,
            handlers: ServerHandlersSection {
                fallible: true,
                ..Default::default()
            },
            validation: Default::default(),
        }),
        ..Default::default()
    };
    let mut analysis = SchemaAnalyzer::new(spec).unwrap().analyze().unwrap();
    let generator = CodeGenerator::new(config);
    let result = generator.generate_all(&mut analysis).expect("generation");
    generator
        .write_files(&result)
        .expect("write generated files");

    let deps = std::fs::read_to_string(output_dir.join("REQUIRED_DEPS.toml")).unwrap();
    std::fs::write(
        temp.path().join("Cargo.toml"),
        format!(
            "[package]\nname = \"generated-handler-errors\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n{deps}\n[dev-dependencies]\nhttp-body-util = \"0.1\"\ntokio = {{ version = \"1\", features = [\"macros\", \"rt\"] }}\ntower = {{ version = \"0.5\", features = [\"util\"] }}\n"
        ),
    )
    .unwrap();
    std::fs::write(
        temp.path().join("src/lib.rs"),
        r##"pub mod generated;

#[cfg(test)]
mod tests {
    use super::generated::*;
    use axum::http::{Request, StatusCode};
    use axum::response::{IntoResponse, Response};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    struct StoreDown;

    impl IntoResponse for StoreDown {
        fn into_response(self) -> Response {
            (StatusCode::SERVICE_UNAVAILABLE, "store is down").into_response()
        }
    }

    #[derive(Clone)]
    struct Api;

    fn load(id: &str) -> Result<String, StoreDown> {
        if id == "broken" { Err(StoreDown) } else { Ok(format!("item {id}")) }
    }

    #[async_trait::async_trait]
    impl ItemsApi for Api {
        type Error = StoreDown;

        async fn get_item(&self, id: String) -> Result<GetItemResponse, StoreDown> {
            Ok(GetItemResponse::Ok(load(&id)?))
        }
    }

    #[async_trait::async_trait]
    impl HealthApi for Api {
        type Error = std::convert::Infallible;

        async fn ping(&self) -> Result<PingResponse, Self::Error> {
            Ok(PingResponse::NoContent)
        }
    }

    async fn get(path: &str) -> (StatusCode, String) {
        let response = build_router(Api, Api)
            .oneshot(Request::get(path).body(axum::body::Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn handler_errors_contract() {
        assert_eq!(get("/items/a1").await, (StatusCode::OK, "item a1".to_string()));
        assert_eq!(
            get("/items/broken").await,
            (StatusCode::SERVICE_UNAVAILABLE, "store is down".to_string())
        );
        assert_eq!(get("/ping").await.0, StatusCode::NO_CONTENT);
    }
}
"##,
    )
    .unwrap();

    let output = Command::new("cargo")
        .args(["test", "--quiet"])
        .current_dir(temp.path())
        .env("CARGO_TARGET_DIR", temp.path().join("cargo-target"))
        .output()
        .expect("scratch cargo test");
    assert!(
        output.status.success(),
        "handler errors contract failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn fallible_option_parses_from_toml() {
    let parsed: ServerSection =
        toml::from_str("framework = \"axum\"\n[handlers]\nfallible = true\n").unwrap();
    assert!(parsed.handlers.fallible);
    assert!(!parsed.handlers.request_parts);
}
