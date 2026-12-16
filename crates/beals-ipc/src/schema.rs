//! Generated `OpenRPC` document and JSON Schema bundle for an IPC API.

use schemars::generate::SchemaSettings;
use schemars::{Schema, SchemaGenerator};
use serde_json::{Value, json};

pub type SchemaFn = fn(&mut SchemaGenerator) -> Schema;

pub struct ParamDoc {
    pub name: &'static str,
    pub required: bool,
    pub schema: SchemaFn,
}

/// A subscription's notifications: their schema and the errors that can end them.
#[derive(Clone, Copy)]
pub struct NotificationDoc {
    /// The notification's method name.
    pub method: &'static str,
    pub schema: SchemaFn,
    /// Names of the errors that can end the subscription (keys of `Api::errors`).
    pub errors: &'static [&'static str],
}

pub struct MethodDoc {
    pub name: &'static str,
    pub summary: &'static str,
    pub params: Vec<ParamDoc>,
    /// `OpenRPC` `paramStructure`; `None` leaves the default ("either": by name or by position).
    pub param_structure: Option<&'static str>,
    pub result: Option<SchemaFn>,
    pub notification: Option<NotificationDoc>,
}

pub fn param(name: &'static str, schema: SchemaFn) -> ParamDoc {
    ParamDoc {
        name,
        required: true,
        schema,
    }
}

/// An ordinary request/reply method.
pub fn method(
    name: &'static str,
    summary: &'static str,
    params: Vec<ParamDoc>,
    result: SchemaFn,
) -> MethodDoc {
    MethodDoc {
        name,
        summary,
        params,
        param_structure: None,
        result: Some(result),
        notification: None,
    }
}

/// An application-defined JSON-RPC error.
pub struct ErrorDoc {
    pub name: &'static str,
    pub code: i32,
    pub description: &'static str,
}

/// The single declaration of an API surface that feeds the `OpenRPC` document.
pub struct Api<'a> {
    /// The `OpenRPC` `info.title`.
    pub title: &'a str,
    /// The JSON Schema bundle's `title`.
    pub bundle_title: &'a str,
    /// The `OpenRPC` `info.version` (the protocol version).
    pub version: &'a str,
    /// The extension key on a method that holds its notification, such as `x-app-notification`.
    pub notification_key: &'a str,
    pub methods: Vec<MethodDoc>,
    pub errors: &'a [ErrorDoc],
}

impl Api<'_> {
    /// Names of every documented method.
    #[must_use]
    pub fn method_names(&self) -> Vec<&'static str> {
        self.methods.iter().map(|m| m.name).collect()
    }

    /// The `OpenRPC` 1.4.1 document for the API (served by `rpc.discover`).
    #[must_use]
    pub fn openrpc_document(&self) -> Value {
        let mut generator = SchemaSettings::draft07()
            .with(|s| s.definitions_path = "/components/schemas".into())
            .into_generator();
        let methods: Vec<Value> = self
            .methods
            .iter()
            .map(|m| {
                let params: Vec<Value> = m
                    .params
                    .iter()
                    .map(|p| json!({"name": p.name, "required": p.required, "schema": (p.schema)(&mut generator).to_value()}))
                    .collect();
                let mut method = json!({"name": m.name, "summary": m.summary, "params": params});
                if let Some(structure) = m.param_structure {
                    method["paramStructure"] = json!(structure);
                }
                if let Some(result) = m.result {
                    method["result"] = json!({"name": "result", "schema": result(&mut generator).to_value()});
                }
                if let Some(notification) = m.notification {
                    method[self.notification_key] = json!({
                        "method": notification.method,
                        "schema": (notification.schema)(&mut generator).to_value(),
                        "errors": error_refs(notification.errors),
                    });
                }
                method
            })
            .collect();
        let schemas = generator.take_definitions(true);
        let errors: serde_json::Map<String, Value> = self
            .errors
            .iter()
            .map(|e| {
                let error = json!({"code": e.code, "message": e.description});
                (e.name.to_owned(), error)
            })
            .collect();
        json!({
            "openrpc": "1.4.1",
            "info": {"title": self.title, "version": self.version},
            "methods": methods,
            "components": {"schemas": schemas, "errors": errors},
        })
    }

    /// A draft-07 JSON Schema bundle of every wire type.
    #[must_use]
    pub fn json_schema_bundle(&self) -> Value {
        let mut generator = SchemaSettings::draft07().into_generator();
        for m in &self.methods {
            for p in &m.params {
                (p.schema)(&mut generator);
            }
            if let Some(result) = m.result {
                result(&mut generator);
            }
            if let Some(notification) = m.notification {
                (notification.schema)(&mut generator);
            }
        }
        json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "title": self.bundle_title,
            "definitions": generator.take_definitions(true),
        })
    }
}

/// `OpenRPC` reference objects pointing at `components.errors`.
fn error_refs(names: &[&str]) -> Vec<Value> {
    names
        .iter()
        .map(|e| json!({"$ref": format!("#/components/errors/{}", e)}))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    const GOLDEN: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/test.openrpc.json"
    );

    #[derive(schemars::JsonSchema)]
    #[allow(dead_code)]
    struct SubscriptionId(#[schemars(range(max = 9_007_199_254_740_991u64))] u64);

    impl SubscriptionId {
        const MAX: u64 = (1 << 53) - 1;
    }

    #[derive(schemars::JsonSchema)]
    #[allow(dead_code)]
    enum Event {
        Changed { value: u32 },
        Gone,
    }

    const ERRORS: &[ErrorDoc] = &[
        ErrorDoc {
            name: "ShuttingDown",
            code: -32001,
            description: "The daemon is shutting down.",
        },
        ErrorDoc {
            name: "Lagged",
            code: -32002,
            description: "The subscriber fell behind.",
        },
    ];

    fn api() -> Api<'static> {
        Api {
            title: "Test daemon",
            bundle_title: "Test IPC types",
            version: "7",
            notification_key: "x-test-notification",
            methods: vec![
                method("daemon.info", "Daemon version.", vec![], |g| {
                    g.subschema_for::<String>()
                }),
                MethodDoc {
                    name: "subscribe",
                    summary: "Live events for the topics.",
                    params: vec![param(
                        "topics",
                        schemars::SchemaGenerator::subschema_for::<Vec<String>>,
                    )],
                    param_structure: None,
                    result: Some(schemars::SchemaGenerator::subschema_for::<SubscriptionId>),
                    notification: Some(NotificationDoc {
                        method: "event",
                        schema: |g| g.subschema_for::<Event>(),
                        errors: &["ShuttingDown", "Lagged"],
                    }),
                },
                MethodDoc {
                    name: "unsubscribe",
                    summary: "Cancels a subscription.",
                    params: vec![param("subscription", |g| {
                        g.subschema_for::<SubscriptionId>()
                    })],
                    param_structure: Some("by-position"),
                    result: Some(schemars::SchemaGenerator::subschema_for::<bool>),
                    notification: None,
                },
            ],
            errors: ERRORS,
        }
    }

    fn find<'a>(doc: &'a Value, name: &str) -> &'a Value {
        doc["methods"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == name)
            .unwrap()
    }

    #[test]
    fn openrpc_shape() {
        let doc = api().openrpc_document();
        assert_eq!(doc["openrpc"], "1.4.1");
        assert_eq!(doc["info"]["title"], "Test daemon");
        assert_eq!(doc["info"]["version"], "7");
        let sub = find(&doc, "subscribe");
        assert_eq!(sub["x-test-notification"]["method"], "event");
        assert!(doc["components"]["schemas"]["Event"].is_object());
        assert!(
            !serde_json::to_string(&doc)
                .unwrap()
                .contains("#/definitions/")
        );
        assert_eq!(api().json_schema_bundle()["title"], "Test IPC types");
    }

    #[test]
    fn every_error_code_is_documented() {
        let api = api();
        let doc = api.openrpc_document();
        for code in api.errors {
            let error = &doc["components"]["errors"][code.name];
            assert_eq!(error["code"], code.code, "{}", code.name);
            assert_eq!(error["message"], code.description);
        }
        let refs = &find(&doc, "subscribe")["x-test-notification"]["errors"];
        assert_eq!(
            refs,
            &json!([
                {"$ref": "#/components/errors/ShuttingDown"},
                {"$ref": "#/components/errors/Lagged"},
            ])
        );
    }

    #[test]
    fn subscription_id_is_documented_as_a_js_safe_integer() {
        let api = api();
        let doc = api.openrpc_document();
        let id_ref = json!({"$ref": "#/components/schemas/SubscriptionId"});
        assert_eq!(find(&doc, "subscribe")["result"]["schema"], id_ref);
        let unsubscribe = find(&doc, "unsubscribe");
        assert_eq!(unsubscribe["params"][0]["schema"], id_ref);
        assert_eq!(unsubscribe["paramStructure"], "by-position");
        let id = &doc["components"]["schemas"]["SubscriptionId"];
        assert_eq!(id["type"], "integer", "{id}");
        assert_eq!(id["minimum"], 0, "{id}");
        assert_eq!(id["maximum"], SubscriptionId::MAX, "{id}");
        assert_eq!(SubscriptionId::MAX, 9_007_199_254_740_991);
        assert!(api.json_schema_bundle()["definitions"]["SubscriptionId"].is_object());
    }

    #[test]
    fn method_names_lists_the_table() {
        assert_eq!(
            api().method_names(),
            ["daemon.info", "subscribe", "unsubscribe"]
        );
    }

    #[test]
    fn document_is_golden() {
        // BEALS_UPDATE_GOLDEN=1 rewrites the file instead of comparing.
        let fresh = serde_json::to_string_pretty(&api().openrpc_document()).unwrap() + "\n";
        if std::env::var_os("BEALS_UPDATE_GOLDEN").is_some() {
            std::fs::create_dir_all(Path::new(GOLDEN).parent().unwrap()).unwrap();
            std::fs::write(GOLDEN, &fresh).unwrap();
        } else {
            let committed = std::fs::read_to_string(GOLDEN)
                .unwrap_or_default()
                .replace("\r\n", "\n");
            assert_eq!(
                committed, fresh,
                "golden file is stale: rerun with BEALS_UPDATE_GOLDEN=1"
            );
        }
    }
}
