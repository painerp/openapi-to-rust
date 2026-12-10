use openapi_to_rust::config::{ServerSection, ServerValidationSection};
use openapi_to_rust::server::codegen::ServerCodegen;
use openapi_to_rust::{CodeGenerator, GeneratorConfig, SchemaAnalyzer};
use serde_json::json;
use std::collections::BTreeMap;
use std::process::Command;

fn spec() -> serde_json::Value {
    let note = json!({
        "required": true,
        "content": { "application/json": { "schema": {
            "type": "object", "required": ["text"], "properties": { "text": { "type": "string" } }
        }}}
    });
    json!({
        "openapi": "3.1.0",
        "info": { "title": "operation body limit", "version": "1" },
        "paths": {
            "/upload": { "post": {
                "operationId": "uploadFile",
                "requestBody": { "required": true, "content": {
                    "multipart/form-data": { "schema": {
                        "type": "object",
                        "properties": { "file": { "type": "string", "format": "binary" } }
                    }}
                }},
                "responses": { "204": { "description": "accepted" } }
            }},
            "/notes": {
                "post": {
                    "operationId": "createNote",
                    "requestBody": note,
                    "responses": { "204": { "description": "accepted" } }
                },
                "put": {
                    "operationId": "replaceNote",
                    "requestBody": note,
                    "responses": { "204": { "description": "accepted" } }
                }
            }
        }
    })
}

fn server(limits: &[(&str, usize)]) -> ServerSection {
    ServerSection {
        framework: "axum".into(),
        raw_response_operations: vec![],
        operations: vec![
            "uploadFile".into(),
            "createNote".into(),
            "replaceNote".into(),
        ],
        prune_models: true,
        handlers: Default::default(),
        validation: ServerValidationSection {
            max_body_bytes: 1024,
            operation_max_body_bytes: limits
                .iter()
                .map(|(operation, limit)| ((*operation).to_string(), *limit))
                .collect::<BTreeMap<_, _>>(),
            ..Default::default()
        },
    }
}

/// `server.validation.operation_max_body_bytes` raises or lowers the body
/// limit of single operations; the others keep `max_body_bytes`.
#[test]
fn operations_can_carry_their_own_body_limit() {
    let temp = tempfile::TempDir::new().expect("temp crate");
    let output_dir = temp.path().join("src/generated");
    let config = GeneratorConfig {
        output_dir: output_dir.clone(),
        module_name: "operation_body_limit".into(),
        enable_async_client: false,
        tracing_enabled: false,
        server: Some(server(&[("uploadFile", 8192), ("replaceNote", 32)])),
        ..Default::default()
    };
    let mut analysis = SchemaAnalyzer::new(spec()).unwrap().analyze().unwrap();
    let generator = CodeGenerator::new(config);
    let result = generator.generate_all(&mut analysis).expect("generation");
    generator
        .write_files(&result)
        .expect("write generated files");

    let deps = std::fs::read_to_string(output_dir.join("REQUIRED_DEPS.toml")).unwrap();
    std::fs::write(
        temp.path().join("Cargo.toml"),
        format!(
            "[package]\nname = \"generated-operation-body-limit\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n{deps}\n[dev-dependencies]\ntokio = {{ version = \"1\", features = [\"macros\", \"rt\"] }}\ntower = {{ version = \"0.5\", features = [\"util\"] }}\n"
        ),
    )
    .unwrap();
    std::fs::write(
        temp.path().join("src/lib.rs"),
        r##"pub mod generated;

#[cfg(test)]
mod tests {
    use super::generated::*;
    use axum::http::{header::CONTENT_TYPE, Method, Request, StatusCode};
    use tower::ServiceExt;

    #[derive(Clone)]
    struct Api;

    #[async_trait::async_trait]
    impl ServerApi for Api {
        async fn upload_file(&self, _body: UploadFileRequest) -> UploadFileResponse {
            UploadFileResponse::NoContent
        }
        async fn create_note(&self, _body: CreateNoteRequest) -> CreateNoteResponse {
            CreateNoteResponse::NoContent
        }
        async fn replace_note(&self, _body: ReplaceNoteRequest) -> ReplaceNoteResponse {
            ReplaceNoteResponse::NoContent
        }
    }

    async fn send(method: Method, path: &str, content_type: &str, body: String) -> StatusCode {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(CONTENT_TYPE, content_type)
            .body(axum::body::Body::from(body))
            .unwrap();
        server_api_router(Api).oneshot(request).await.unwrap().status()
    }

    async fn upload(bytes: usize) -> StatusCode {
        let body = format!(
            "--XBOUNDARY\r\nContent-Disposition: form-data; name=\"file\"; filename=\"f\"\r\n\r\n{}\r\n--XBOUNDARY--\r\n",
            "x".repeat(bytes)
        );
        send(Method::POST, "/upload", "multipart/form-data; boundary=XBOUNDARY", body).await
    }

    async fn note(method: Method, bytes: usize) -> StatusCode {
        let body = format!(r#"{{"text":"{}"}}"#, "x".repeat(bytes));
        send(method, "/notes", "application/json", body).await
    }

    #[tokio::test]
    async fn operation_body_limit_contract() {
        // Raised to 8192 for the upload only.
        assert_eq!(upload(4096).await, StatusCode::NO_CONTENT);
        assert_ne!(upload(16384).await, StatusCode::NO_CONTENT);
        // The router-wide 1024 still applies to an operation without an entry.
        assert_eq!(note(Method::POST, 512).await, StatusCode::NO_CONTENT);
        assert_eq!(note(Method::POST, 4096).await, StatusCode::PAYLOAD_TOO_LARGE);
        // Lowered to 32 for one method of the same path.
        assert_eq!(note(Method::PUT, 8).await, StatusCode::NO_CONTENT);
        assert_eq!(note(Method::PUT, 512).await, StatusCode::PAYLOAD_TOO_LARGE);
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
        "operation body limit contract failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn operation_body_limits_are_validated() {
    let analysis = SchemaAnalyzer::new(spec()).unwrap().analyze().unwrap();
    let config = GeneratorConfig::default();
    for (limits, expected) in [
        (
            vec![("unknownOperation", 4096)],
            "server.validation.operation_max_body_bytes: `unknownOperation` must also be selected",
        ),
        (vec![("uploadFile", 0)], "between 1 and 67108864"),
        (vec![("uploadFile", 67_108_865)], "between 1 and 67108864"),
    ] {
        let server = server(&limits);
        let error = ServerCodegen::new(&config, &analysis, &server)
            .generate()
            .expect_err("invalid limit");
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn a_custom_method_cannot_carry_its_own_limit() {
    let spec = json!({
        "openapi": "3.2.0",
        "info": { "title": "operation body limit", "version": "1" },
        "paths": { "/search": { "query": {
            "operationId": "search",
            "requestBody": { "required": true, "content": {
                "application/json": { "schema": { "type": "object" } }
            }},
            "responses": { "204": { "description": "ok" } }
        }}}
    });
    let analysis = SchemaAnalyzer::new(spec).unwrap().analyze().unwrap();
    let mut server = server(&[("search", 4096)]);
    server.operations = vec!["search".into()];
    let error = ServerCodegen::new(&GeneratorConfig::default(), &analysis, &server)
        .generate()
        .expect_err("custom method");
    assert!(
        error.to_string().contains("custom method `QUERY`"),
        "{error}"
    );
}
