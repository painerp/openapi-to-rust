use openapi_to_rust::config::ServerSection;
use openapi_to_rust::{CodeGenerator, GeneratorConfig, SchemaAnalyzer};
use serde_json::json;
use std::process::Command;

/// A file part whose content type is outside `encoding.<field>.contentType`
/// is rejected; a part that declares none is accepted.
#[test]
fn multipart_file_part_must_match_its_declared_media_types() {
    let spec = json!({
        "openapi": "3.1.0",
        "info": { "title": "multipart part media type", "version": "1" },
        "paths": { "/upload": { "post": {
            "operationId": "uploadFile",
            "requestBody": { "required": true, "content": {
                "multipart/form-data": {
                    "schema": {
                        "type": "object",
                        "properties": {
                            "document": { "type": "string", "format": "binary" },
                            "picture": { "type": "string", "format": "binary" },
                            "anything": { "type": "string", "format": "binary" }
                        }
                    },
                    "encoding": {
                        "document": { "contentType": "application/pdf, image/png" },
                        "picture": { "contentType": "image/*" }
                    }
                }
            }},
            "responses": { "204": { "description": "accepted" } }
        }}}
    });
    let temp = tempfile::TempDir::new().expect("temp crate");
    let output_dir = temp.path().join("src/generated");
    let config = GeneratorConfig {
        output_dir: output_dir.clone(),
        module_name: "multipart_part_media_type".into(),
        enable_async_client: false,
        tracing_enabled: false,
        server: Some(ServerSection {
            framework: "axum".into(),
            raw_response_operations: vec![],
            operations: vec!["uploadFile".into()],
            prune_models: true,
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
            "[package]\nname = \"generated-multipart-part-media-type\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n{deps}\n[dev-dependencies]\nhttp-body-util = \"0.1\"\ntokio = {{ version = \"1\", features = [\"macros\", \"rt\"] }}\ntower = {{ version = \"0.5\", features = [\"util\"] }}\n"
        ),
    )
    .unwrap();
    std::fs::write(
        temp.path().join("src/lib.rs"),
        r##"pub mod generated;

#[cfg(test)]
mod tests {
    use super::generated::*;
    use axum::http::{header::CONTENT_TYPE, Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[derive(Clone)]
    struct Api;

    #[async_trait::async_trait]
    impl ServerApi for Api {
        async fn upload_file(&self, _body: UploadFileRequest) -> UploadFileResponse {
            UploadFileResponse::NoContent
        }
    }

    async fn upload(field: &str, content_type: Option<&str>) -> (StatusCode, String) {
        let content_type = content_type
            .map(|value| format!("Content-Type: {value}\r\n"))
            .unwrap_or_default();
        let body = format!(
            "--XBOUNDARY\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"f\"\r\n{content_type}\r\nbytes\r\n--XBOUNDARY--\r\n"
        );
        let request = Request::post("/upload")
            .header(CONTENT_TYPE, "multipart/form-data; boundary=XBOUNDARY")
            .body(axum::body::Body::from(body))
            .unwrap();
        let response = server_api_router(Api).oneshot(request).await.unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn part_media_type_contract() {
        for (field, content_type) in [
            ("document", Some("application/pdf")),
            ("document", Some("IMAGE/PNG; q=1")),
            ("document", None),
            ("picture", Some("image/webp")),
            ("anything", Some("application/zip")),
        ] {
            let (status, body) = upload(field, content_type).await;
            assert_eq!(status, StatusCode::NO_CONTENT, "{field} {content_type:?}: {body}");
        }
        for (field, content_type) in [
            ("document", "application/zip"),
            ("document", "image/jpeg"),
            ("picture", "application/pdf"),
        ] {
            let (status, body) = upload(field, Some(content_type)).await;
            assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{field} {content_type}: {body}");
            let problem: ProblemDetails = serde_json::from_str(&body).unwrap();
            assert_eq!(problem.code, "unsupported_media_type");
        }
    }
}
"##,
    )
    .unwrap();

    let output = Command::new("cargo")
        .args(["test", "--quiet"])
        .current_dir(temp.path())
        .env(
            "CARGO_TARGET_DIR",
            "target/generated-multipart-part-media-type",
        )
        .output()
        .expect("scratch cargo test");
    assert!(
        output.status.success(),
        "multipart part media type contract failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
