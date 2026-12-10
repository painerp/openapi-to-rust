use openapi_to_rust::config::{ServerHandlersSection, ServerSection};
use openapi_to_rust::{CodeGenerator, GeneratorConfig, SchemaAnalyzer};
use serde_json::json;
use std::process::Command;

/// `server.handlers.request_parts` hands every trait method the request's
/// method, URI, headers and extensions ahead of its declared inputs.
#[test]
fn trait_methods_receive_request_parts_when_enabled() {
    let spec = json!({
        "openapi": "3.1.0",
        "info": { "title": "request parts", "version": "1" },
        "paths": {
            "/items/{id}": { "put": {
                "operationId": "putItem",
                "parameters": [
                    { "name": "id", "in": "path", "required": true, "schema": { "type": "string" } },
                    { "name": "dry", "in": "query", "schema": { "type": "boolean" } }
                ],
                "requestBody": { "required": true, "content": {
                    "application/json": { "schema": { "$ref": "#/components/schemas/Item" } }
                }},
                "responses": { "200": { "description": "who asked", "content": {
                    "text/plain": { "schema": { "type": "string" } }
                }}}
            }},
            "/ping": { "get": {
                "operationId": "ping",
                "responses": { "200": { "description": "who asked", "content": {
                    "text/plain": { "schema": { "type": "string" } }
                }}}
            }}
        },
        "components": { "schemas": { "Item": {
            "type": "object", "required": ["name"], "properties": { "name": { "type": "string" } }
        }}}
    });
    let temp = tempfile::TempDir::new().expect("temp crate");
    let output_dir = temp.path().join("src/generated");
    let config = GeneratorConfig {
        output_dir: output_dir.clone(),
        module_name: "request_parts".into(),
        enable_async_client: false,
        tracing_enabled: false,
        server: Some(ServerSection {
            framework: "axum".into(),
            raw_response_operations: vec![],
            operations: vec!["putItem".into(), "ping".into()],
            prune_models: true,
            handlers: ServerHandlersSection {
                request_parts: true,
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
            "[package]\nname = \"generated-request-parts\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n{deps}\n[dev-dependencies]\nhttp-body-util = \"0.1\"\ntokio = {{ version = \"1\", features = [\"macros\", \"rt\"] }}\ntower = {{ version = \"0.5\", features = [\"util\"] }}\n"
        ),
    )
    .unwrap();
    std::fs::write(
        temp.path().join("src/lib.rs"),
        r##"pub mod generated;

#[cfg(test)]
mod tests {
    use super::generated::*;
    use axum::http::{request::Parts, Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[derive(Clone)]
    struct Caller(&'static str);

    #[derive(Clone)]
    struct Api;

    fn describe(parts: &Parts) -> String {
        format!(
            "{} {} token={:?} caller={:?}",
            parts.method,
            parts.uri,
            parts.headers.get("authorization").map(|value| value.to_str().unwrap()),
            parts.extensions.get::<Caller>().map(|caller| caller.0),
        )
    }

    #[async_trait::async_trait]
    impl ServerApi for Api {
        async fn put_item(
            &self,
            request_parts: Parts,
            id: String,
            dry: Option<bool>,
            body: Item,
        ) -> PutItemResponse {
            PutItemResponse::Ok(format!("{} id={id} dry={dry:?} name={}", describe(&request_parts), body.name))
        }

        async fn ping(&self, request_parts: Parts) -> PingResponse {
            PingResponse::Ok(describe(&request_parts))
        }
    }

    async fn call(request: Request<axum::body::Body>) -> (StatusCode, String) {
        // What an authentication middleware would do.
        let app = server_api_router(Api).layer(axum::middleware::from_fn(
            |mut request: axum::extract::Request, next: axum::middleware::Next| async move {
                request.extensions_mut().insert(Caller("alice"));
                next.run(request).await
            },
        ));
        let response = app.oneshot(request).await.unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn request_parts_contract() {
        let (status, body) = call(
            Request::put("/items/a1?dry=true")
                .header("content-type", "application/json")
                .header("authorization", "Bearer t")
                .body(axum::body::Body::from(r#"{"name":"lamp"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body,
            r#"PUT /items/a1?dry=true token=Some("Bearer t") caller=Some("alice") id=a1 dry=Some(true) name=lamp"#
        );

        let (status, body) = call(Request::get("/ping").body(axum::body::Body::empty()).unwrap()).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body, r#"GET /ping token=None caller=Some("alice")"#);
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
        "request parts contract failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn handlers_section_is_omitted_from_toml_when_default() {
    let section = ServerSection {
        framework: "axum".into(),
        raw_response_operations: vec![],
        operations: vec!["ping".into()],
        prune_models: false,
        handlers: Default::default(),
        validation: Default::default(),
    };
    assert!(!toml::to_string(&section).unwrap().contains("handlers"));

    let parsed: ServerSection =
        toml::from_str("framework = \"axum\"\n[handlers]\nrequest_parts = true\n").unwrap();
    assert!(parsed.handlers.request_parts);
}

#[test]
fn a_parameter_named_like_the_argument_is_a_generation_error() {
    let spec = json!({
        "openapi": "3.1.0",
        "info": { "title": "request parts collision", "version": "1" },
        "paths": { "/ping": { "get": {
            "operationId": "ping",
            "parameters": [
                { "name": "request-parts", "in": "query", "schema": { "type": "string" } }
            ],
            "responses": { "204": { "description": "ok" } }
        }}}
    });
    let config = GeneratorConfig {
        enable_async_client: false,
        server: Some(ServerSection {
            framework: "axum".into(),
            raw_response_operations: vec![],
            operations: vec!["ping".into()],
            prune_models: true,
            handlers: ServerHandlersSection {
                request_parts: true,
                ..Default::default()
            },
            validation: Default::default(),
        }),
        ..Default::default()
    };
    let mut analysis = SchemaAnalyzer::new(spec).unwrap().analyze().unwrap();
    let error = CodeGenerator::new(config)
        .generate_all(&mut analysis)
        .expect_err("colliding parameter");
    let message = format!("{error:#}");
    assert!(
        message.contains("`ping` parameter `request-parts`"),
        "{message}"
    );
}
