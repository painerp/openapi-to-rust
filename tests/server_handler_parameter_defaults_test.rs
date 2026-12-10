use openapi_to_rust::config::{ServerHandlersSection, ServerSection};
use openapi_to_rust::{CodeGenerator, GeneratorConfig, SchemaAnalyzer};
use serde_json::json;
use std::process::Command;

/// `server.handlers.parameter_defaults` passes an optional query parameter
/// with a `default` as a plain value and fills the default in when it is absent.
#[test]
fn optional_query_parameters_arrive_with_their_default() {
    let spec = json!({
        "openapi": "3.1.0",
        "info": { "title": "parameter defaults", "version": "1" },
        "paths": { "/items": { "get": {
            "operationId": "listItems",
            "parameters": [
                { "name": "limit", "in": "query", "schema": {
                    "type": "integer", "format": "int32", "minimum": 1, "maximum": 50, "default": 20
                }},
                { "name": "open", "in": "query", "schema": { "type": "boolean", "default": false } },
                { "name": "sort", "in": "query", "schema": { "$ref": "#/components/schemas/Sort" } },
                { "name": "tone", "in": "query", "schema": {
                    "type": "string", "enum": ["warm", "cold"], "default": "warm"
                }},
                { "name": "label", "in": "query", "schema": { "type": "string", "default": "all" } },
                { "name": "cursor", "in": "query", "schema": { "type": "string" } },
                { "name": "tags", "in": "query", "schema": {
                    "type": "array", "items": { "type": "string" }, "default": ["a"]
                }}
            ],
            "responses": { "200": { "description": "what arrived", "content": {
                "text/plain": { "schema": { "type": "string" } }
            }}}
        }}},
        "components": { "schemas": { "Sort": {
            "type": "string", "enum": ["distance", "popularity"], "default": "distance"
        }}}
    });
    let temp = tempfile::TempDir::new().expect("temp crate");
    let output_dir = temp.path().join("src/generated");
    let config = GeneratorConfig {
        output_dir: output_dir.clone(),
        module_name: "parameter_defaults".into(),
        enable_async_client: false,
        tracing_enabled: false,
        server: Some(ServerSection {
            framework: "axum".into(),
            raw_response_operations: vec![],
            operations: vec!["listItems".into()],
            prune_models: true,
            handlers: ServerHandlersSection {
                parameter_defaults: true,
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
            "[package]\nname = \"generated-parameter-defaults\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n{deps}\n[dev-dependencies]\nhttp-body-util = \"0.1\"\ntokio = {{ version = \"1\", features = [\"macros\", \"rt\"] }}\ntower = {{ version = \"0.5\", features = [\"util\"] }}\n"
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
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[derive(Clone)]
    struct Api;

    #[async_trait::async_trait]
    impl ServerApi for Api {
        async fn list_items(
            &self,
            limit: i32,
            open: bool,
            sort: Sort,
            tone: ListItemsTone,
            label: String,
            cursor: Option<String>,
            tags: Option<Vec<String>>,
        ) -> ListItemsResponse {
            ListItemsResponse::Ok(format!(
                "limit={limit} open={open} sort={sort:?} tone={tone:?} label={label} cursor={cursor:?} tags={tags:?}"
            ))
        }
    }

    async fn get(query: &str) -> (StatusCode, String) {
        let request = Request::get(format!("/items?{query}"))
            .body(axum::body::Body::empty())
            .unwrap();
        let response = server_api_router(Api).oneshot(request).await.unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn parameter_defaults_contract() {
        assert_eq!(
            get("").await,
            (
                StatusCode::OK,
                "limit=20 open=false sort=Distance tone=Warm label=all cursor=None tags=None".to_string()
            )
        );
        assert_eq!(
            get("limit=5&open=true&sort=popularity&tone=cold&label=x&cursor=c&tags=t").await,
            (
                StatusCode::OK,
                r#"limit=5 open=true sort=Popularity tone=Cold label=x cursor=Some("c") tags=Some(["t"])"#.to_string()
            )
        );
        // A sent value is still validated.
        assert_eq!(get("limit=99").await.0, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(get("sort=bogus").await.0, StatusCode::UNPROCESSABLE_ENTITY);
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
        "parameter defaults contract failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_default_outside_its_schema_is_a_generation_error() {
    let spec = json!({
        "openapi": "3.1.0",
        "info": { "title": "parameter defaults", "version": "1" },
        "paths": { "/items": { "get": {
            "operationId": "listItems",
            "parameters": [
                { "name": "limit", "in": "query", "schema": {
                    "type": "integer", "maximum": 50, "default": 100
                }}
            ],
            "responses": { "204": { "description": "ok" } }
        }}}
    });
    let config = GeneratorConfig {
        enable_async_client: false,
        server: Some(ServerSection {
            framework: "axum".into(),
            raw_response_operations: vec![],
            operations: vec!["listItems".into()],
            prune_models: true,
            handlers: ServerHandlersSection {
                parameter_defaults: true,
                ..Default::default()
            },
            validation: Default::default(),
        }),
        ..Default::default()
    };
    let mut analysis = SchemaAnalyzer::new(spec).unwrap().analyze().unwrap();
    let error = CodeGenerator::new(config)
        .generate_all(&mut analysis)
        .expect_err("invalid default");
    let message = format!("{error:#}");
    assert!(
        message.contains("`listItems` query parameter `limit`"),
        "{message}"
    );
}

/// A default that might not decode into the handler's type is left alone, so
/// the parameter keeps its `Option` and its previous behaviour.
#[test]
fn doubtful_defaults_keep_their_option() {
    let spec = json!({
        "openapi": "3.0.3",
        "info": { "title": "parameter defaults", "version": "1" },
        "paths": { "/items": { "get": {
            "operationId": "listItems",
            "parameters": [
                { "name": "api", "in": "query", "schema": {
                    "type": "integer", "format": "int32", "default": 7
                }},
                { "name": "limit", "in": "query", "schema": { "$ref": "#/components/schemas/Limit" } },
                { "name": "wrapped", "in": "query", "schema": {
                    "allOf": [{ "$ref": "#/components/schemas/Limit" }], "default": 9
                }},
                { "name": "untyped", "in": "query", "schema": { "default": 5 } },
                { "name": "nullable", "in": "query", "schema": {
                    "type": "string", "nullable": true, "default": null
                }},
                { "name": "whole", "in": "query", "schema": { "type": "integer", "default": 20.0 } },
                { "name": "nested", "in": "query", "schema": {
                    "$ref": "#/components/schemas/Holder/properties/Sort"
                }}
            ],
            "responses": { "200": { "description": "what arrived", "content": {
                "text/plain": { "schema": { "type": "string" } }
            }}}
        }}},
        "components": { "schemas": {
            "Limit": { "type": "integer", "minimum": 1, "default": 20 },
            "Sort": { "type": "string", "enum": ["distance"], "default": "distance" },
            "Holder": { "type": "object", "properties": {
                "Sort": { "type": "string", "enum": ["a", "b"] }
            }}
        }}
    });
    let temp = tempfile::TempDir::new().expect("temp crate");
    let output_dir = temp.path().join("src/generated");
    let config = GeneratorConfig {
        output_dir: output_dir.clone(),
        module_name: "parameter_defaults".into(),
        enable_async_client: false,
        tracing_enabled: false,
        server: Some(ServerSection {
            framework: "axum".into(),
            raw_response_operations: vec![],
            operations: vec!["listItems".into()],
            prune_models: true,
            handlers: ServerHandlersSection {
                parameter_defaults: true,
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
            "[package]\nname = \"generated-parameter-defaults-doubtful\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n{deps}\n[dev-dependencies]\nhttp-body-util = \"0.1\"\ntokio = {{ version = \"1\", features = [\"macros\", \"rt\"] }}\ntower = {{ version = \"0.5\", features = [\"util\"] }}\n"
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
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[derive(Clone)]
    struct Api;

    #[async_trait::async_trait]
    impl ServerApi for Api {
        async fn list_items(
            &self,
            api: i32,
            limit: Option<String>,
            wrapped: Option<String>,
            untyped: Option<String>,
            nullable: Option<String>,
            whole: Option<i64>,
            nested: Option<String>,
        ) -> ListItemsResponse {
            ListItemsResponse::Ok(format!(
                "api={api} limit={limit:?} wrapped={wrapped:?} untyped={untyped:?} nullable={nullable:?} whole={whole:?} nested={nested:?}"
            ))
        }
    }

    #[tokio::test]
    async fn doubtful_defaults_contract() {
        let request = Request::get("/items").body(axum::body::Body::empty()).unwrap();
        let response = server_api_router(Api).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            String::from_utf8(body.to_vec()).unwrap(),
            "api=7 limit=None wrapped=None untyped=None nullable=None whole=None nested=None"
        );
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
        "doubtful defaults contract failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
