use openapi_to_rust::config::{ServerSection, ServerValidationSection};
use openapi_to_rust::{CodeGenerator, GeneratorConfig, SchemaAnalyzer};
use serde_json::json;
use std::process::Command;

fn run(validation_enabled: bool, assertions: &str) {
    let spec = json!({
        "openapi": "3.1.0",
        "info": { "title": "query decode location", "version": "1" },
        "paths": { "/items": { "get": {
            "operationId": "listItems",
            "parameters": [
                { "name": "limit", "in": "query", "schema": { "type": "integer", "format": "int32" } },
                { "name": "active", "in": "query", "schema": { "type": "boolean" } },
                { "name": "a/b", "in": "query", "schema": { "type": "integer", "format": "int32" } },
                { "name": "ids", "in": "query", "schema": {
                    "type": "array", "items": { "type": "integer", "format": "int32" }
                }}
            ],
            "responses": { "204": { "description": "ok" } }
        }}}
    });
    let temp = tempfile::TempDir::new().expect("temp crate");
    let output_dir = temp.path().join("src/generated");
    let config = GeneratorConfig {
        output_dir: output_dir.clone(),
        module_name: "query_decode_location".into(),
        enable_async_client: false,
        tracing_enabled: false,
        server: Some(ServerSection {
            framework: "axum".into(),
            raw_response_operations: vec![],
            operations: vec!["listItems".into()],
            prune_models: true,
            handlers: Default::default(),
            validation: ServerValidationSection {
                enabled: validation_enabled,
                ..Default::default()
            },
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
            "[package]\nname = \"generated-query-decode-location\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n{deps}\n[dev-dependencies]\nhttp-body-util = \"0.1\"\nserde_json = \"1\"\ntokio = {{ version = \"1\", features = [\"macros\", \"rt\"] }}\ntower = {{ version = \"0.5\", features = [\"util\"] }}\n"
        ),
    )
    .unwrap();
    std::fs::write(
        temp.path().join("src/lib.rs"),
        format!(
            r##"pub mod generated;

#[cfg(test)]
mod tests {{
    use super::generated::*;
    use axum::http::{{Request, StatusCode}};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[derive(Clone)]
    struct Api;

    #[async_trait::async_trait]
    impl ServerApi for Api {{
        async fn list_items(
            &self,
            _limit: Option<i32>,
            _active: Option<bool>,
            _a_b: Option<i32>,
            _ids: Option<Vec<i32>>,
        ) -> ListItemsResponse {{
            ListItemsResponse::NoContent
        }}
    }}

    async fn get(query: &str) -> (StatusCode, serde_json::Value) {{
        let request = Request::get(format!("/items?{{query}}"))
            .body(axum::body::Body::empty())
            .unwrap();
        let response = server_api_router(Api).oneshot(request).await.unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&body).unwrap_or_default())
    }}

    #[tokio::test]
    async fn query_decode_contract() {{
        assert_eq!(get("limit=5&active=true&a%2Fb=1&ids=1&ids=2").await.0, StatusCode::NO_CONTENT);
{assertions}
    }}
}}
"##
        ),
    )
    .unwrap();

    let output = Command::new("cargo")
        .args(["test", "--quiet"])
        .current_dir(temp.path())
        .env("CARGO_TARGET_DIR", "target/generated-query-decode-location")
        .output()
        .expect("scratch cargo test");
    assert!(
        output.status.success(),
        "query decode contract (validation enabled: {validation_enabled}) failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A query value that cannot be decoded is reported at its own parameter.
#[test]
fn malformed_query_value_names_its_parameter() {
    run(
        true,
        r#"
        for (query, location) in [
            ("limit=abc", "/query/limit"),
            ("limit=5&active=maybe", "/query/active"),
            ("limit=1&limit=2", "/query/limit"),
            ("a%2Fb=x", "/query/a~1b"),
            ("ids=1&ids=x", "/query/ids"),
            ("limit=%zz", "/query"),
        ] {
            let (status, problem) = get(query).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
            assert_eq!(problem["code"], "malformed_parameter", "{query}");
            assert_eq!(problem["errors"][0]["location"], location, "{query}");
        }
"#,
    );
}

/// Without validation the handler keeps its `{"error": message}` body.
#[test]
fn malformed_query_value_keeps_its_message_without_validation() {
    run(
        false,
        r#"
        let (status, body) = get("limit=abc").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let message = body["error"].as_str().unwrap();
        assert!(message.starts_with("invalid query value for `limit`"), "{message}");
"#,
    );
}
