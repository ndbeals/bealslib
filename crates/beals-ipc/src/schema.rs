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

/// Declares an application's JSON-RPC error codes once, and makes everything that has to list them.
///
/// Each code is one line: a name, its number and its description. The macro makes the enum
/// (`#[repr(i32)]`, deriving `Debug`, `Clone`, `Copy`, `PartialEq`, `Eq` and `Hash`; derive more
/// with your own `#[derive]`), and on it:
///
/// - `ALL`: every code, in the order declared.
/// - `DOCS`: the same as [`ErrorDoc`]s, which is what [`Api::errors`] takes.
/// - `code`, `name` and `description`.
///
/// A code can't be missing from the document, because nothing is listed twice. Two equal numbers
/// don't compile. Attributes on the enum and on a variant (doc comments, `#[deprecated]`,
/// `#[default]`) are kept on it; an attribute that has to apply to the variant's other uses, such
/// as `#[cfg]`, is not supported.
///
/// A number can be a constant, such as those that the apps share (`rpc::codes`, feature `rpc`).
///
/// There is no builder for an error object: it needs jsonrpsee, which a macro can't check for.
/// Add one in an `impl` block of your own.
///
/// ```
/// use beals_ipc::schema::Api;
///
/// beals_ipc::error_codes! {
///     /// The app's JSON-RPC errors.
///     pub enum ErrorCode {
///         /// The daemon is shutting down.
///         ShuttingDown = -32001 => "The daemon is shutting down.",
///         /// A subscriber fell behind.
///         Lagged = -32002 => "The subscriber fell behind.",
///     }
/// }
///
/// assert_eq!(ErrorCode::Lagged.code(), -32002);
/// assert_eq!(ErrorCode::ALL.len(), ErrorCode::DOCS.len());
/// let api = Api {
///     title: "My daemon",
///     bundle_title: "My daemon types",
///     version: "1",
///     notification_key: "x-app-notification",
///     methods: vec![],
///     errors: ErrorCode::DOCS,
/// };
/// assert_eq!(api.openrpc_document()["components"]["errors"]["Lagged"]["code"], -32002);
/// ```
#[macro_export]
macro_rules! error_codes {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[$variant_meta:meta])*
                $variant:ident = $code:expr => $description:literal
            ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[repr(i32)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        $vis enum $name {
            $($(#[$variant_meta])* $variant = $code,)*
        }

        // A deprecated variant is still listed here.
        #[allow(deprecated)]
        impl $name {
            /// Every code, in the order they are declared.
            pub const ALL: &[$name] = &[$($name::$variant,)*];
            /// Every code as `Api::errors` takes them, in the same order.
            pub const DOCS: &[$crate::schema::ErrorDoc] = &[$(
                $crate::schema::ErrorDoc {
                    name: stringify!($variant),
                    code: $code,
                    description: $description,
                },
            )*];
            /// The numeric JSON-RPC error code.
            #[must_use]
            pub const fn code(self) -> i32 {
                self as i32
            }
            /// The key under `components.errors` in the `OpenRPC` document.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self { $($name::$variant => stringify!($variant),)* }
            }
            /// What the code means, for the `OpenRPC` document.
            #[must_use]
            pub const fn description(self) -> &'static str {
                match self { $($name::$variant => $description,)* }
            }
        }
    };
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

    fn golden(name: &str) -> String {
        format!(
            "{}/tests/golden/{name}",
            std::env::var("CARGO_MANIFEST_DIR").unwrap()
        )
    }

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

    crate::error_codes! {
        /// Codes made by the macro.
        #[derive(Default, PartialOrd, Ord)]
        enum TestCode {
            /// The daemon is shutting down.
            #[default]
            ShuttingDown = -32001 => "The daemon is shutting down.",
            /// A subscriber fell behind.
            Lagged = -32002 => "The subscriber fell behind.",
            /// No longer sent.
            #[deprecated = "gone"]
            Old = -32003 => "Not sent any more.",
        }
    }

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
    fn error_codes_macro_lists_every_code_once_in_order() {
        assert_eq!(TestCode::ALL.len(), 3);
        assert_eq!(TestCode::ALL.len(), TestCode::DOCS.len());
        for (code, doc) in TestCode::ALL.iter().zip(TestCode::DOCS) {
            assert_eq!(code.code(), doc.code);
            assert_eq!(code.name(), doc.name);
            assert_eq!(code.description(), doc.description);
        }
        assert_eq!(TestCode::Lagged.code(), -32002);
        assert_eq!(TestCode::Lagged.name(), "Lagged");
        assert_eq!(TestCode::DOCS[0].code, -32001);
        assert_eq!(TestCode::DOCS[1].description, "The subscriber fell behind.");
        // The generated code is usable in a const.
        const LAGGED: i32 = TestCode::Lagged.code();
        assert_eq!(LAGGED, -32002);
    }

    #[test]
    fn error_codes_macro_keeps_the_callers_attributes() {
        // `#[derive(Default, PartialOrd, Ord)]` on the enum and `#[default]` on a variant arrived.
        assert_eq!(TestCode::default(), TestCode::ShuttingDown);
        assert!(TestCode::Lagged < TestCode::ShuttingDown);
        // The macro's own derives are there too.
        let copy = TestCode::Lagged;
        assert_eq!(copy, TestCode::Lagged);
        assert_eq!(format!("{copy:?}"), "Lagged");
    }

    #[test]
    fn every_macro_code_is_in_the_document() {
        let mut api = api();
        api.errors = TestCode::DOCS;
        let doc = api.openrpc_document();
        let errors = doc["components"]["errors"].as_object().unwrap();
        assert_eq!(errors.len(), TestCode::ALL.len());
        for code in TestCode::ALL {
            let error = &errors[code.name()];
            assert_eq!(error["code"], code.code());
            assert_eq!(error["message"], code.description());
        }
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
        beals_golden::check(golden("test.openrpc.json"), &fresh, "BEALS_UPDATE_GOLDEN");
    }

    #[test]
    fn bundle_is_golden() {
        let fresh = serde_json::to_string_pretty(&api().json_schema_bundle()).unwrap() + "\n";
        beals_golden::check(golden("test.schema.json"), &fresh, "BEALS_UPDATE_GOLDEN");
    }
}
