use openapi_to_rust::{CodeGenerator, GeneratorConfig, SchemaAnalyzer};
use serde_json::{Value, json};

fn generate(schemas: Value) -> String {
    let spec = json!({
        "openapi": "3.1.0",
        "info": { "title": "variant-event-suffix", "version": "1.0.0" },
        "paths": {},
        "components": { "schemas": schemas }
    });

    let mut analyzer = SchemaAnalyzer::new(spec).expect("spec should parse");
    let mut analysis = analyzer.analyze().expect("spec should analyze");
    CodeGenerator::new(GeneratorConfig::default())
        .generate(&mut analysis)
        .expect("spec should generate")
}

fn branch(tag: &str) -> Value {
    json!({
        "type": "object",
        "required": ["type"],
        "properties": { "type": { "type": "string", "enum": [tag] } }
    })
}

fn union(branches: &[(&str, &str)]) -> Value {
    let mut schemas = serde_json::Map::new();
    let mut one_of = Vec::new();
    let mut mapping = serde_json::Map::new();
    for (name, tag) in branches {
        let reference = format!("#/components/schemas/{name}");
        schemas.insert((*name).into(), branch(tag));
        one_of.push(json!({ "$ref": reference }));
        mapping.insert((*tag).into(), reference.into());
    }
    schemas.insert(
        "Item".into(),
        json!({
            "oneOf": one_of,
            "discriminator": { "propertyName": "type", "mapping": mapping }
        }),
    );
    Value::Object(schemas)
}

/// The variant names of `enum Item`, in declaration order.
fn variants(generated: &str) -> Vec<String> {
    let body = generated
        .split("pub enum Item {")
        .nth(1)
        .expect("enum Item")
        .split('}')
        .next()
        .unwrap();
    body.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#') && !line.starts_with("//") && !line.is_empty())
        .map(|line| line.trim_end_matches(',').to_string())
        .collect()
}

#[test]
fn event_suffix_stays_on_a_name_that_would_shadow_a_sibling() {
    let generated = generate(union(&[
        ("PinnedArticle", "article"),
        ("PinnedEvent", "event"),
        ("PinnedVideo", "video"),
    ]));
    assert_eq!(
        variants(&generated),
        [
            "PinnedArticle(PinnedArticle)",
            "PinnedEvent(PinnedEvent)",
            "PinnedVideo(PinnedVideo)"
        ]
    );

    // A sibling with exactly the shortened name used to push one of them to `Foo2`.
    let generated = generate(union(&[("Foo", "foo"), ("FooEvent", "event")]));
    assert_eq!(variants(&generated), ["Foo(Foo)", "FooEvent(FooEvent)"]);
}

#[test]
fn event_suffix_is_still_dropped_everywhere_else() {
    let generated = generate(union(&[
        ("SessionStartedEvent", "started"),
        ("SessionEndedEvent", "ended"),
    ]));
    assert_eq!(
        variants(&generated),
        [
            "SessionStarted(SessionStartedEvent)",
            "SessionEnded(SessionEndedEvent)"
        ]
    );

    // An unrelated sibling without the suffix does not rename the others.
    let generated = generate(union(&[
        ("MessageStartEvent", "start"),
        ("MessageStopEvent", "stop"),
        ("ErrorResponse", "error"),
    ]));
    assert_eq!(
        variants(&generated),
        [
            "MessageStart(MessageStartEvent)",
            "MessageStop(MessageStopEvent)",
            "ErrorResponse(ErrorResponse)"
        ]
    );

    // Neither does a sibling that shares the prefix but also carries the suffix,
    // or one that merely starts with the same letters.
    let generated = generate(union(&[
        ("CreatedEvent", "created"),
        ("CreatedAtEvent", "created_at"),
        ("PinEvent", "pin"),
        ("Pinned", "pinned"),
    ]));
    assert_eq!(
        variants(&generated),
        [
            "Created(CreatedEvent)",
            "CreatedAt(CreatedAtEvent)",
            "Pin(PinEvent)",
            "Pinned(Pinned)"
        ]
    );
}

#[test]
fn wrapped_and_inline_branches_follow_the_same_rule() {
    let mut schemas = union(&[("PinnedArticle", "article")]);
    schemas["PinnedEvent"] = branch("event");
    let item = &mut schemas["Item"];
    item["oneOf"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "allOf": [{ "$ref": "#/components/schemas/PinnedEvent" }] }));
    item["discriminator"]["mapping"]["event"] = json!("#/components/schemas/PinnedEvent");
    let generated = generate(schemas);
    assert_eq!(
        variants(&generated),
        ["PinnedArticle(PinnedArticle)", "PinnedEvent(PinnedEvent)"]
    );

    let generated = generate(json!({
        "Item": {
            "oneOf": [branch("pinned_article"), branch("pinned_event")],
            "discriminator": { "propertyName": "type" }
        }
    }));
    let names: Vec<String> = variants(&generated)
        .into_iter()
        .map(|variant| variant.split('(').next().unwrap().to_string())
        .collect();
    assert_eq!(names, ["PinnedArticle", "PinnedEvent"]);
}
