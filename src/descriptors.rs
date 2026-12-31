//! The public API as the embedded descriptor set describes it: every operation, whether it reads, changes or destroys, its request
//! fields and their comments, and how its answer is laid out for a person.

use std::collections::{BTreeMap, HashMap, HashSet};

use buffa::{ExtensionSet as _, Message as _, UnknownFieldData};
use buffa_descriptor::generated::descriptor::field_descriptor_proto::{Label, Type};
use buffa_descriptor::generated::descriptor::{
    DescriptorProto, EnumDescriptorProto, FieldDescriptorProto, FileDescriptorProto,
    FileDescriptorSet, MethodOptions,
};
use cli_engine::{Alignment, TableColumn, Tier};
use serde_json::{Map, Value, json};

const DESCRIPTORS: &[u8] = include_bytes!("../api/phron.binpb");

/// The protobuf package of the public API.
pub const PACKAGE: &str = "zonhoren.phron.v1";

// Field numbers of `google/protobuf/descriptor.proto`, which comment paths are written in.
const FILE_MESSAGE_TYPE: i32 = 4;
const FILE_SERVICE: i32 = 6;
const MESSAGE_FIELD: i32 = 2;
const SERVICE_METHOD: i32 = 2;
/// The field number in `google.protobuf.MethodOptions` of the option `operation_tier` of `zonhoren/phron/v1/operation.proto`.
const OPERATION_TIER: u32 = 50001;
/// How deep the fields of a message typed as JSON are described.
const SHAPE_DEPTH: usize = 4;
/// Long texts: a table that is too wide for the terminal loses its last columns first, so these come late.
const LONG: &[&str] = &["public_key", "description", "user_data"];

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
    /// What it does to what exists.
    pub tier: Tier,
    pub fields: Vec<Field>,
    /// The answer's fields as a person reads them in a terminal.
    pub view: Vec<TableColumn>,
    /// The answer's lists, by JSON name: the API leaves an empty one out.
    pub lists: Vec<String>,
    /// The answer's own fields, by JSON name.
    pub answer: Vec<String>,
    /// The list `--filter` and `--fields` cut down, for an operation that lists.
    pub items: Option<Items>,
    /// The enum values the answer can hold, as a person reads them: by the JSON name of the field, what is sent to what is typed.
    pub words: Words,
}

pub type Words = BTreeMap<String, BTreeMap<String, String>>;

/// The list in an answer and the JSON names of one item's fields.
#[derive(Debug, Clone)]
pub struct Items {
    pub field: String,
    pub names: Vec<String>,
}

fn descriptor_set() -> Result<FileDescriptorSet, String> {
    FileDescriptorSet::decode_from_slice(DESCRIPTORS)
        .map_err(|e| format!("the embedded API description cannot be read: {e}"))
}

/// The tier the description gives an operation. A value this build does not know is destructive.
fn marked_tier(options: &MethodOptions) -> Option<Tier> {
    options
        .unknown_fields()
        .iter()
        .rfind(|field| field.number == OPERATION_TIER)
        .map(|field| match field.data {
            UnknownFieldData::Varint(1) => Tier::Read,
            UnknownFieldData::Varint(2) => Tier::Mutate,
            _ => Tier::Destructive,
        })
}

/// Every operation of the public API.
pub fn methods() -> Result<Vec<Method>, String> {
    let set = descriptor_set()?;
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
                let output = method.output_type.as_deref().unwrap_or_default();
                let help = comment(
                    file,
                    &[
                        FILE_SERVICE,
                        index(service_index),
                        SERVICE_METHOD,
                        index(method_index),
                    ],
                );
                let name = format!("{service_name}/{method_name}");
                methods.push(Method {
                    // An operation the description says nothing about is destructive.
                    tier: marked_tier(&method.options).unwrap_or(Tier::Destructive),
                    name,
                    help: described(method_name, &help),
                    view: types.view(output, 0),
                    lists: types.lists(output),
                    answer: types.names(output),
                    items: types.items(method_name, output),
                    words: types.words(output),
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

/// An operation's comment without its name in front: `ListServers lists ...` is `Lists ...`. One without a comment is its name in
/// words.
fn described(method: &str, comment: &str) -> String {
    if comment.is_empty() {
        return capitalized(
            &screaming_snake(method)
                .to_ascii_lowercase()
                .replace('_', " "),
        );
    }
    comment
        .strip_prefix(method)
        .and_then(|rest| rest.strip_prefix(char::is_whitespace))
        .map_or_else(|| comment.to_string(), capitalized)
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// `ipv4_address_id` as `IPv4 address ID`. The API's older amounts are named `..._usd` whatever currency they are in, which the
/// `currency` beside them says, so the heading names none.
fn heading(name: &str) -> String {
    let words: Vec<&str> = name
        .strip_suffix("_usd")
        .unwrap_or(name)
        .split('_')
        .map(|word| match word {
            "id" => "ID",
            "ids" => "IDs",
            "ip" => "IP",
            "ipv4" => "IPv4",
            "ipv6" => "IPv6",
            "ssh" => "SSH",
            "url" => "URL",
            "vcpus" => "vCPUs",
            "gib" => "GiB",
            "dns" => "DNS",
            other => other,
        })
        .collect();
    let text = words.join(" ");
    if text.starts_with("vCPU") {
        text
    } else {
        capitalized(&text)
    }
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

    /// The fields of the message `type_name` as columns: what it is and its state first, its lists and messages last.
    fn view(&self, type_name: &str, depth: usize) -> Vec<TableColumn> {
        let Some(message) = self.messages.get(type_name) else {
            return Vec::new();
        };
        let mut columns: Vec<(u8, TableColumn)> = message
            .message
            .field
            .iter()
            .map(|field| {
                let described = self.field(field, String::new());
                // A bucket somewhere is read by its name: a replication rule says little without its two.
                if !described.repeated
                    && field.type_name.as_deref() == Some(".zonhoren.phron.v1.StorageBucketRef")
                {
                    let path = format!("{}.bucketName", described.json);
                    let column = TableColumn::new(path, heading(&described.name));
                    return (0, column.hide_when_empty(true).essential(true));
                }
                // What a row is read for: never hidden and never cut short.
                let mut column = TableColumn::new(described.json, heading(&described.name))
                    .hide_when_empty(true)
                    .essential(matches!(
                        described.name.as_str(),
                        "id" | "name"
                            | "address"
                            | "amount"
                            | "currency"
                            | "url"
                            | "access_token"
                            | "stable_name_token"
                            | "text"
                            // Deleting such a copy loses the disk.
                            | "only_copy_of_disk"
                            // Such a copy cannot be restored.
                            | "damaged"
                            // Why a disk backup failed, which its state alone does not say.
                            | "failure_reason"
                    ));
                if matches!(
                    described.kind,
                    Kind::Int32 | Kind::Uint32 | Kind::Int64 | Kind::Uint64 | Kind::Float
                ) {
                    column = column.align(Alignment::Right);
                }
                let rank = match described.name.as_str() {
                    _ if described.repeated || described.kind == Kind::Json => 3,
                    "id" | "name" | "state" => 0,
                    // Another thing's ID is long and says little to a person, like the long texts.
                    other if other.ends_with("_id") || LONG.contains(&other) => 2,
                    _ => 1,
                };
                if described.kind == Kind::Json && depth < SHAPE_DEPTH {
                    let nested =
                        self.view(field.type_name.as_deref().unwrap_or_default(), depth + 1);
                    let is_map = described
                        .shape
                        .is_some_and(|shape| shape.get("additionalProperties").is_some());
                    if !nested.is_empty() && !is_map {
                        column = column.nested(nested);
                    }
                }
                (rank, column)
            })
            .collect();
        columns.sort_by_key(|(rank, _)| *rank);
        columns.into_iter().map(|(_, column)| column).collect()
    }

    /// The JSON names of the lists directly in the message `type_name`.
    fn lists(&self, type_name: &str) -> Vec<String> {
        self.messages
            .get(type_name)
            .into_iter()
            .flat_map(|message| &message.message.field)
            .map(|field| self.field(field, String::new()))
            .filter(|field| field.repeated)
            .map(|field| field.json)
            .collect()
    }

    /// The JSON names of the fields of the message `type_name`.
    fn names(&self, type_name: &str) -> Vec<String> {
        self.messages
            .get(type_name)
            .into_iter()
            .flat_map(|message| &message.message.field)
            .map(|field| self.field(field, String::new()).json)
            .collect()
    }

    /// The list a `List...` operation answers is its first list of messages. Another operation answers a list when that is the
    /// only thing in its answer that is not a plain value.
    fn items(&self, method: &str, type_name: &str) -> Option<Items> {
        let fields = &self.messages.get(type_name)?.message.field;
        let structured: Vec<&FieldDescriptorProto> = fields
            .iter()
            .filter(|field| {
                field.r#type == Some(Type::TYPE_MESSAGE)
                    && field.type_name.as_deref() != Some(".google.protobuf.Timestamp")
            })
            .collect();
        if !method.starts_with("List") && structured.len() != 1 {
            return None;
        }
        let list = structured
            .iter()
            .find(|field| field.label == Some(Label::LABEL_REPEATED))?;
        Some(Items {
            field: self.field(list, String::new()).json,
            names: self.names(list.type_name.as_deref().unwrap_or_default()),
        })
    }

    /// The enum values in the message `type_name` and the messages in it.
    fn words(&self, type_name: &str) -> Words {
        let mut words = Words::new();
        let mut seen = HashSet::new();
        let mut next = vec![type_name];
        while let Some(type_name) = next.pop() {
            let Some(message) = self.messages.get(type_name) else {
                continue;
            };
            if !seen.insert(type_name) {
                continue;
            }
            for field in &message.message.field {
                let inner = field.type_name.as_deref().unwrap_or_default();
                if field.r#type == Some(Type::TYPE_ENUM) {
                    let name = self.field(field, String::new()).json;
                    words.entry(name).or_default().extend(
                        self.enum_values(inner)
                            .into_iter()
                            .map(|(typed, sent)| (sent, typed)),
                    );
                } else {
                    next.push(inner);
                }
            }
        }
        words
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

    /// `MethodOptions` as the wire has them with `operation_tier` set to `value`.
    fn options(value: u8) -> MethodOptions {
        MethodOptions::decode_from_slice(&[0x88, 0xb5, 0x18, value]).unwrap()
    }

    #[test]
    fn the_tier_is_read_from_the_method_option() {
        assert_eq!(marked_tier(&options(1)), Some(Tier::Read));
        assert_eq!(marked_tier(&options(2)), Some(Tier::Mutate));
        assert_eq!(marked_tier(&options(3)), Some(Tier::Destructive));
        assert_eq!(marked_tier(&options(0)), Some(Tier::Destructive));
        assert_eq!(marked_tier(&options(9)), Some(Tier::Destructive));
        assert_eq!(marked_tier(&MethodOptions::default()), None);
    }

    #[test]
    fn every_operation_says_its_tier() {
        let set = descriptor_set().unwrap();
        for file in set
            .file
            .iter()
            .filter(|f| f.package.as_deref() == Some(PACKAGE))
        {
            for method in file.service.iter().flat_map(|service| &service.method) {
                assert!(marked_tier(&method.options).is_some(), "{:?}", method.name);
            }
        }
    }

    #[test]
    fn a_comment_is_read_without_the_operations_name() {
        assert_eq!(
            described("ListServers", "ListServers lists the Servers."),
            "Lists the Servers."
        );
        assert_eq!(described("ListServers", "Every Server."), "Every Server.");
        assert_eq!(
            described("GetCustomOperatingSystem", ""),
            "Get custom operating system"
        );
        assert!(methods().unwrap().iter().all(|m| !m.help.is_empty()));
    }

    #[test]
    fn a_heading_is_the_fields_name_in_words() {
        assert_eq!(heading("ipv4_address_id"), "IPv4 address ID");
        assert_eq!(heading("created_at"), "Created at");
        assert_eq!(heading("max_vcpus"), "Max vCPUs");
        assert_eq!(heading("month_to_date_cost_usd"), "Month to date cost");
    }

    #[test]
    fn the_state_comes_right_after_the_name() {
        let methods = methods().unwrap();
        let list = methods
            .iter()
            .find(|m| m.name == "WorkspaceService/ListWorkspaces")
            .unwrap();
        assert_eq!(list.lists, ["workspaces"]);
        let row = list.view[0].nested.as_ref().unwrap();
        let first: Vec<&str> = row.iter().take(3).map(|c| c.field.as_str()).collect();
        assert_eq!(first, ["id", "name", "state"]);
    }

    #[test]
    fn a_replication_rule_names_its_two_buckets() {
        let methods = methods().unwrap();
        let list = methods
            .iter()
            .find(|m| m.name == "StorageService/ListStorageReplicationRules")
            .unwrap();
        let rules = list.view.iter().find(|c| c.field == "rules").unwrap();
        let row = rules.nested.as_ref().unwrap();
        let first: Vec<&str> = row.iter().take(4).map(|c| c.field.as_str()).collect();
        assert_eq!(
            first,
            ["id", "source.bucketName", "destination.bucketName", "state"]
        );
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
