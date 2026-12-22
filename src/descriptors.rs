//! The public API as the embedded descriptor set describes it: every operation, its request fields and their comments.

use std::collections::HashMap;

use buffa::Message as _;
use buffa_descriptor::generated::descriptor::field_descriptor_proto::{Label, Type};
use buffa_descriptor::generated::descriptor::{
    DescriptorProto, EnumDescriptorProto, FieldDescriptorProto, FileDescriptorProto,
    FileDescriptorSet,
};
use serde_json::{Map, Value, json};

const DESCRIPTORS: &[u8] = include_bytes!("../api/phron.binpb");

/// The protobuf package of the public API.
pub const PACKAGE: &str = "zonhoren.phron.v1";

// Field numbers of `google/protobuf/descriptor.proto`, which comment paths are written in.
const FILE_MESSAGE_TYPE: i32 = 4;
const FILE_SERVICE: i32 = 6;
const MESSAGE_FIELD: i32 = 2;
const SERVICE_METHOD: i32 = 2;
/// How deep the fields of a message typed as JSON are described.
const SHAPE_DEPTH: usize = 4;

/// What a request field takes on the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// Text, including timestamps (RFC 3339), durations and base64 bytes.
    Text,
    Bool,
    Int32,
    Uint32,
    Int64,
    Uint64,
    Float,
    /// The values as `(what is typed, what is sent)`.
    Enum(Vec<(String, String)>),
    /// A message or a map, typed as JSON.
    Json,
}

/// One field of a request.
#[derive(Debug, Clone)]
pub struct Field {
    /// The proto name, such as `server_id`.
    pub name: String,
    /// The JSON name, such as `serverId`.
    pub json: String,
    pub kind: Kind,
    pub repeated: bool,
    /// Declared `optional`: unset differs from the zero value.
    pub optional: bool,
    pub help: String,
    /// For a field typed as JSON: the JSON Schema of one value, with the names and enum values that are sent.
    pub shape: Option<Value>,
}

/// One operation of the API.
#[derive(Debug, Clone)]
pub struct Method {
    /// `Service/Method`, such as `ServerService/CreateServer`.
    pub name: String,
    pub help: String,
    pub fields: Vec<Field>,
}

/// Every operation of the public API.
pub fn methods() -> Result<Vec<Method>, String> {
    let set = FileDescriptorSet::decode_from_slice(DESCRIPTORS)
        .map_err(|e| format!("the embedded API description cannot be read: {e}"))?;
    let types = Types::of(&set);
    let mut methods = Vec::new();
    for file in &set.file {
        if file.package.as_deref() != Some(PACKAGE) {
            continue;
        }
        for (service_index, service) in file.service.iter().enumerate() {
            let service_name = service.name.as_deref().unwrap_or_default();
            for (method_index, method) in service.method.iter().enumerate() {
                let method_name = method.name.as_deref().unwrap_or_default();
                let input = method.input_type.as_deref().unwrap_or_default();
                let Some(request) = types.messages.get(input) else {
                    return Err(format!("{method_name}: no description of {input}"));
                };
                methods.push(Method {
                    name: format!("{service_name}/{method_name}"),
                    help: comment(
                        file,
                        &[
                            FILE_SERVICE,
                            index(service_index),
                            SERVICE_METHOD,
                            index(method_index),
                        ],
                    ),
                    fields: request
                        .message
                        .field
                        .iter()
                        .enumerate()
                        .map(|(field_index, field)| {
                            let help = request.index.map_or_else(String::new, |message_index| {
                                comment(
                                    request.file,
                                    &[
                                        FILE_MESSAGE_TYPE,
                                        index(message_index),
                                        MESSAGE_FIELD,
                                        index(field_index),
                                    ],
                                )
                            });
                            types.field(field, help)
                        })
                        .collect(),
                });
            }
        }
    }
    Ok(methods)
}

fn index(i: usize) -> i32 {
    i32::try_from(i).unwrap_or(i32::MAX)
}

/// The comment above the declaration at `path`, as written.
fn comment(file: &FileDescriptorProto, path: &[i32]) -> String {
    file.source_code_info
        .location
        .iter()
        .find(|location| location.path == path)
        .and_then(|location| location.leading_comments.as_deref())
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

struct Message<'a> {
    file: &'a FileDescriptorProto,
    /// Its position in the file, for a top-level message (the only kind a request is).
    index: Option<usize>,
    message: &'a DescriptorProto,
}

/// Messages and enums by their full name with a leading dot, as fields name them.
struct Types<'a> {
    messages: HashMap<String, Message<'a>>,
    enums: HashMap<String, &'a EnumDescriptorProto>,
}

impl<'a> Types<'a> {
    fn of(set: &'a FileDescriptorSet) -> Self {
        let mut types = Self {
            messages: HashMap::new(),
            enums: HashMap::new(),
        };
        for file in &set.file {
            let scope = format!(".{}", file.package.as_deref().unwrap_or_default());
            for enumeration in &file.enum_type {
                types.add_enum(&scope, enumeration);
            }
            for (i, message) in file.message_type.iter().enumerate() {
                types.add_message(&scope, file, Some(i), message);
            }
        }
        types
    }

    fn add_enum(&mut self, scope: &str, enumeration: &'a EnumDescriptorProto) {
        let name = enumeration.name.as_deref().unwrap_or_default();
        self.enums.insert(format!("{scope}.{name}"), enumeration);
    }

    fn add_message(
        &mut self,
        scope: &str,
        file: &'a FileDescriptorProto,
        index: Option<usize>,
        message: &'a DescriptorProto,
    ) {
        let full = format!("{scope}.{}", message.name.as_deref().unwrap_or_default());
        for enumeration in &message.enum_type {
            self.add_enum(&full, enumeration);
        }
        for nested in &message.nested_type {
            self.add_message(&full, file, None, nested);
        }
        self.messages.insert(
            full,
            Message {
                file,
                index,
                message,
            },
        );
    }

    fn field(&self, field: &FieldDescriptorProto, help: String) -> Field {
        let name = field.name.clone().unwrap_or_default();
        let type_name = field.type_name.as_deref().unwrap_or_default();
        let kind = match field.r#type {
            Some(Type::TYPE_BOOL) => Kind::Bool,
            Some(Type::TYPE_INT32 | Type::TYPE_SINT32 | Type::TYPE_SFIXED32) => Kind::Int32,
            Some(Type::TYPE_UINT32 | Type::TYPE_FIXED32) => Kind::Uint32,
            Some(Type::TYPE_INT64 | Type::TYPE_SINT64 | Type::TYPE_SFIXED64) => Kind::Int64,
            Some(Type::TYPE_UINT64 | Type::TYPE_FIXED64) => Kind::Uint64,
            Some(Type::TYPE_FLOAT | Type::TYPE_DOUBLE) => Kind::Float,
            Some(Type::TYPE_ENUM) => Kind::Enum(self.enum_values(type_name)),
            Some(Type::TYPE_MESSAGE)
                if type_name == ".google.protobuf.Timestamp"
                    || type_name == ".google.protobuf.Duration" =>
            {
                Kind::Text
            }
            Some(Type::TYPE_MESSAGE | Type::TYPE_GROUP) => Kind::Json,
            _ => Kind::Text,
        };
        let is_map = self
            .messages
            .get(type_name)
            .is_some_and(|m| m.message.options.map_entry == Some(true));
        let shape = (kind == Kind::Json).then(|| {
            if is_map {
                self.value_schema(field, 0)
            } else {
                self.message_schema(type_name, 0)
            }
        });
        Field {
            shape,
            json: field.json_name.clone().unwrap_or_else(|| name.clone()),
            name,
            kind,
            repeated: field.label == Some(Label::LABEL_REPEATED) && !is_map,
            optional: field.proto3_optional == Some(true),
            help,
        }
    }

    /// The JSON Schema of the message `type_name`.
    fn message_schema(&self, type_name: &str, depth: usize) -> Value {
        let Some(message) = self.messages.get(type_name) else {
            return json!({ "type": "object" });
        };
        if depth >= SHAPE_DEPTH {
            return json!({ "type": "object" });
        }
        let properties: Map<String, Value> = message
            .message
            .field
            .iter()
            .map(|field| {
                let name = field
                    .json_name
                    .clone()
                    .or_else(|| field.name.clone())
                    .unwrap_or_default();
                (name, self.value_schema(field, depth + 1))
            })
            .collect();
        json!({ "type": "object", "properties": properties })
    }

    /// The JSON Schema of a field inside a message.
    fn value_schema(&self, field: &FieldDescriptorProto, depth: usize) -> Value {
        let type_name = field.type_name.as_deref().unwrap_or_default();
        if let Some(entry) = self
            .messages
            .get(type_name)
            .filter(|m| m.message.options.map_entry == Some(true))
        {
            let value = entry
                .message
                .field
                .iter()
                .find(|f| f.number == Some(2))
                .map_or_else(|| json!({}), |f| self.value_schema(f, depth + 1));
            return json!({ "type": "object", "additionalProperties": value });
        }
        let one = match field.r#type {
            Some(Type::TYPE_BOOL) => json!({ "type": "boolean" }),
            Some(
                Type::TYPE_INT32
                | Type::TYPE_SINT32
                | Type::TYPE_SFIXED32
                | Type::TYPE_UINT32
                | Type::TYPE_FIXED32
                | Type::TYPE_INT64
                | Type::TYPE_SINT64
                | Type::TYPE_SFIXED64
                | Type::TYPE_UINT64
                | Type::TYPE_FIXED64,
            ) => json!({ "type": "integer" }),
            Some(Type::TYPE_FLOAT | Type::TYPE_DOUBLE) => json!({ "type": "number" }),
            Some(Type::TYPE_ENUM) => {
                let values: Vec<String> = self
                    .enum_values(type_name)
                    .into_iter()
                    .map(|(_, sent)| sent)
                    .collect();
                json!({ "type": "string", "enum": values })
            }
            Some(Type::TYPE_MESSAGE) if type_name == ".google.protobuf.Timestamp" => {
                json!({ "type": "string", "format": "date-time" })
            }
            Some(Type::TYPE_MESSAGE) if type_name != ".google.protobuf.Duration" => {
                self.message_schema(type_name, depth)
            }
            _ => json!({ "type": "string" }),
        };
        if field.label == Some(Label::LABEL_REPEATED) {
            json!({ "type": "array", "items": one })
        } else {
            one
        }
    }

    /// The choices of an enum, without its zero value: `LOAD_BALANCER_TYPE_LB11` of `LoadBalancerType` is typed `lb11`.
    fn enum_values(&self, type_name: &str) -> Vec<(String, String)> {
        let Some(enumeration) = self.enums.get(type_name) else {
            return Vec::new();
        };
        let prefix = format!(
            "{}_",
            screaming_snake(enumeration.name.as_deref().unwrap_or_default())
        );
        enumeration
            .value
            .iter()
            .filter(|value| value.number != Some(0))
            .filter_map(|value| value.name.as_deref())
            .map(|full| {
                let short = full.strip_prefix(&prefix).unwrap_or(full);
                (
                    short.to_ascii_lowercase().replace('_', "-"),
                    full.to_string(),
                )
            })
            .collect()
    }
}

/// `LoadBalancerType` as `LOAD_BALANCER_TYPE`.
fn screaming_snake(name: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = name.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        let starts_word = i > 0
            && c.is_ascii_uppercase()
            && (chars[i - 1].is_ascii_lowercase()
                || chars[i - 1].is_ascii_digit()
                || chars.get(i + 1).is_some_and(char::is_ascii_lowercase));
        if starts_word {
            out.push('_');
        }
        out.push(c.to_ascii_uppercase());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_enum_name_is_split_into_words() {
        assert_eq!(screaming_snake("LoadBalancerType"), "LOAD_BALANCER_TYPE");
        assert_eq!(screaming_snake("Ipv4Kind"), "IPV4_KIND");
    }

    #[test]
    fn the_descriptions_carry_fields_and_comments() {
        let methods = methods().unwrap();
        let stop = methods
            .iter()
            .find(|m| m.name == "ServerService/StopServer")
            .unwrap();
        let force = stop.fields.iter().find(|f| f.name == "force").unwrap();
        assert_eq!(force.kind, Kind::Bool);
        assert!(methods.iter().any(|m| !m.help.is_empty()));
    }

    #[test]
    fn a_field_typed_as_json_is_described() {
        let methods = methods().unwrap();
        let create = methods
            .iter()
            .find(|m| m.name == "ServerService/CreateServer")
            .unwrap();
        let size = create.fields.iter().find(|f| f.name == "size").unwrap();
        let shape = size.shape.as_ref().unwrap();
        assert_eq!(shape["properties"]["memoryGib"]["type"], "integer");
        assert!(
            !shape["properties"]["tier"]["enum"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
}
