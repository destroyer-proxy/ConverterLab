use super::{Capability, Context, Setting};
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::fmt;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

const TEXT_LIMIT: u64 = 8 * 1024 * 1024;
const MAX_DEPTH: usize = 48;
const MAX_XML_NODES: u32 = 100_000;

pub(crate) fn capabilities() -> Vec<Capability> {
    vec![
        Capability::new(
            "data",
            &["json", "yaml", "toml", "csv", "xml"],
            "json",
            vec![
                Setting::select(
                    "formatStyle",
                    "JSON formatting",
                    &["pretty", "minified"],
                    "pretty",
                ),
                Setting::toggle("xmlMapping", "Use ordered XML tree mapping", false),
            ],
            "CSV headers become object keys and values remain strings. Arbitrary XML requires confirming the ordered tree mapping.",
        ),
        Capability::new(
            "data",
            &["json", "yaml", "toml", "csv", "xml"],
            "yaml",
            vec![Setting::toggle(
                "xmlMapping",
                "Use ordered XML tree mapping",
                false,
            )],
            "Writes JSON-compatible YAML. Arbitrary XML requires confirming the ordered tree mapping.",
        ),
        Capability::new(
            "data",
            &["json", "yaml", "toml"],
            "toml",
            vec![],
            "TOML conversion requires a root table and representable values. Native dates are retained during TOML validation.",
        ),
        Capability::new(
            "data",
            &["json", "yaml", "toml", "csv"],
            "csv",
            vec![],
            "Requires uniform objects with string values. Nested objects, inconsistent columns and non-string cells are rejected.",
        ),
        Capability::new(
            "data",
            &["json", "yaml", "toml", "csv", "xml"],
            "xml",
            vec![],
            "Writes typed ConverterLab XML for structured data. Existing XML is validated and exported as UTF-8.",
        ),
    ]
}

pub(crate) fn convert(ctx: &Context<'_>) -> Result<(), String> {
    ctx.check_cancelled()?;
    let text = read_text(ctx.source, TEXT_LIMIT)?;
    let output = if ctx.input == "xml" && ctx.output == "xml" {
        let _ = xml_document(&text)?;
        normalize_xml_declaration(text)?.into_bytes()
    } else if ctx.input == "toml" && ctx.output == "toml" {
        let value: toml::Table = toml::from_str(&text).map_err(describe)?;
        toml::to_string_pretty(&value)
            .map_err(describe)?
            .into_bytes()
    } else if ctx.input == "csv" && ctx.output == "csv" {
        validate_csv_syntax(&text)?;
        let mut reader = csv::Reader::from_reader(text.as_bytes());
        let headers = reader.headers().map_err(describe)?.clone();
        validate_headers(&headers)?;
        let mut writer = csv::Writer::from_writer(Vec::new());
        writer.write_record(&headers).map_err(describe)?;
        for record in reader.records() {
            ctx.check_cancelled()?;
            writer
                .write_record(&record.map_err(describe)?)
                .map_err(describe)?;
        }
        writer.into_inner().map_err(describe)?
    } else {
        let data = match ctx.input {
            "json" => strict_json(&text)?,
            "yaml" => yaml_value(serde_yaml_ng::from_str(&text).map_err(describe)?, 0)?,
            "toml" => toml_value(toml::from_str(&text).map_err(describe)?, 0)?,
            "csv" => read_csv(&text, ctx)?,
            "xml" => read_xml(&text, ctx.flag("xmlMapping"))?,
            _ => return Err("Unsupported data source".into()),
        };
        ctx.check_cancelled()?;
        match ctx.output {
            "json" if ctx.choice("formatStyle") == Some("minified") => {
                serde_json::to_vec(&data).map_err(describe)?
            }
            "json" => serde_json::to_vec_pretty(&data).map_err(describe)?,
            "yaml" => serde_yaml_ng::to_string(&data)
                .map_err(describe)?
                .into_bytes(),
            "toml" => write_toml(data)?.into_bytes(),
            "csv" => write_csv(&data, ctx)?,
            "xml" => write_xml(&data)?.into_bytes(),
            _ => return Err("Unsupported data target".into()),
        }
    };
    ctx.check_cancelled()?;
    File::create(ctx.destination)
        .and_then(|mut file| file.write_all(&output))
        .map_err(describe)
}

fn describe(error: impl fmt::Display) -> String {
    error.to_string()
}

pub(super) fn read_bytes(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    File::open(path)
        .map_err(describe)?
        .take(limit + 1)
        .read_to_end(&mut output)
        .map_err(describe)?;
    if output.len() as u64 > limit {
        return Err(format!(
            "Input exceeds the {} MiB limit",
            limit / (1024 * 1024)
        ));
    }
    Ok(output)
}

pub(super) fn read_text(path: &Path, limit: u64) -> Result<String, String> {
    let bytes = read_bytes(path, limit)?;
    decode_text(&bytes)
}

pub(super) fn decode_text(bytes: &[u8]) -> Result<String, String> {
    let text = if let Some(bytes) = bytes.strip_prefix(&[0xff, 0xfe]) {
        utf16(bytes, u16::from_le_bytes)?
    } else if let Some(bytes) = bytes.strip_prefix(&[0xfe, 0xff]) {
        utf16(bytes, u16::from_be_bytes)?
    } else if let Some(bytes) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        std::str::from_utf8(bytes).map_err(describe)?.to_owned()
    } else {
        std::str::from_utf8(bytes)
            .map_err(|_| "Use UTF-8 or UTF-16 with a byte order mark")?
            .to_owned()
    };
    if text.contains('\0') {
        return Err("Text contains a NUL character".into());
    }
    Ok(text)
}

fn utf16(bytes: &[u8], unpack: fn([u8; 2]) -> u16) -> Result<String, String> {
    let (units, trailing) = bytes.as_chunks::<2>();
    if !trailing.is_empty() {
        return Err("Malformed UTF-16 byte sequence".into());
    }
    char::decode_utf16(units.iter().map(|chunk| unpack(*chunk)))
        .collect::<Result<String, _>>()
        .map_err(describe)
}

struct StrictJson(Value);

impl<'de> Deserialize<'de> for StrictJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct DataVisitor;
        impl<'de> Visitor<'de> for DataVisitor {
            type Value = StrictJson;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("JSON with unique object keys")
            }
            fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
                Ok(StrictJson(value.into()))
            }
            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
                Ok(StrictJson(value.into()))
            }
            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
                Ok(StrictJson(value.into()))
            }
            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
                Ok(StrictJson(value.into()))
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(StrictJson(value.into()))
            }
            fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
                Ok(StrictJson(value.into()))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(StrictJson(Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut input: A) -> Result<Self::Value, A::Error> {
                let mut output = Vec::new();
                while let Some(StrictJson(value)) = input.next_element()? {
                    output.push(value);
                }
                Ok(StrictJson(Value::Array(output)))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut input: A) -> Result<Self::Value, A::Error> {
                let mut output = Map::new();
                while let Some((key, StrictJson(value))) =
                    input.next_entry::<String, StrictJson>()?
                {
                    if output.insert(key.clone(), value).is_some() {
                        return Err(de::Error::custom(format!("Duplicate JSON key {key:?}")));
                    }
                }
                Ok(StrictJson(Value::Object(output)))
            }
        }
        deserializer.deserialize_any(DataVisitor)
    }
}

fn strict_json(text: &str) -> Result<Value, String> {
    let value = serde_json::from_str::<StrictJson>(text)
        .map(|value| value.0)
        .map_err(describe)?;
    // serde_json can model arbitrarily large integer tokens as floating-point
    // numbers. Check the source tokens to avoid silently rounding integers.
    let mut characters = text.char_indices().peekable();
    while let Some((start, character)) = characters.next() {
        if character == '"' {
            while let Some((_, character)) = characters.next() {
                if character == '"' {
                    break;
                }
                if character == '\\' {
                    characters.next();
                }
            }
        } else if character.is_ascii_digit() || character == '-' {
            while characters
                .next_if(|(_, next)| next.is_ascii_digit() || "+-eE.".contains(*next))
                .is_some()
            {}
            let end = characters.peek().map_or(text.len(), |(index, _)| *index);
            let token = &text[start..end];
            if !token.contains(['.', 'e', 'E'])
                && token.parse::<i64>().is_err()
                && token.parse::<u64>().is_err()
            {
                return Err(
                    "JSON integer exceeds the native signed or unsigned 64-bit range".into(),
                );
            }
        }
    }
    Ok(value)
}

fn depth_ok(depth: usize) -> Result<(), String> {
    if depth > MAX_DEPTH {
        Err("Data nesting exceeds 48 levels".into())
    } else {
        Ok(())
    }
}

fn yaml_value(value: serde_yaml_ng::Value, depth: usize) -> Result<Value, String> {
    use serde_yaml_ng::Value as Yaml;
    depth_ok(depth)?;
    match value {
        Yaml::Null => Ok(Value::Null),
        Yaml::Bool(value) => Ok(value.into()),
        Yaml::String(value) => Ok(value.into()),
        Yaml::Number(value) => {
            if let Some(value) = value.as_i64() {
                Ok(value.into())
            } else if let Some(value) = value.as_u64() {
                Ok(value.into())
            } else if let Some(value) = value.as_f64().filter(|value| value.is_finite()) {
                Ok(value.into())
            } else {
                Err("YAML number is outside the supported finite range".into())
            }
        }
        Yaml::Sequence(values) => Ok(Value::Array(
            values
                .into_iter()
                .map(|value| yaml_value(value, depth + 1))
                .collect::<Result<_, _>>()?,
        )),
        Yaml::Mapping(values) => Ok(Value::Object(
            values
                .into_iter()
                .map(|(key, value)| {
                    let Yaml::String(key) = key else {
                        return Err("YAML object keys must be strings".into());
                    };
                    Ok((key, yaml_value(value, depth + 1)?))
                })
                .collect::<Result<_, String>>()?,
        )),
        Yaml::Tagged(_) => Err("Custom YAML type tags cannot be represented safely".into()),
    }
}

fn toml_value(value: toml::Value, depth: usize) -> Result<Value, String> {
    use toml::Value as Toml;
    depth_ok(depth)?;
    match value {
        Toml::String(value) => Ok(value.into()),
        Toml::Integer(value) => Ok(value.into()),
        Toml::Float(value) if value.is_finite() => Ok(value.into()),
        Toml::Float(_) => Err("Non-finite TOML numbers cannot be represented".into()),
        Toml::Boolean(value) => Ok(value.into()),
        Toml::Datetime(_) => Err("Native TOML dates have no equivalent in the target format. Convert the dates to quoted strings first.".into()),
        Toml::Array(values) => Ok(Value::Array(values.into_iter().map(|value| toml_value(value, depth + 1)).collect::<Result<_, _>>()?)),
        Toml::Table(values) => Ok(Value::Object(values.into_iter().map(|(key, value)| {
            Ok((key, toml_value(value, depth + 1)?))
        }).collect::<Result<_, String>>()?)),
    }
}

fn write_toml(value: Value) -> Result<String, String> {
    fn convert(value: Value, depth: usize) -> Result<toml::Value, String> {
        use toml::Value as Toml;
        depth_ok(depth)?;
        match value {
            Value::Null => Err("TOML cannot represent null values".into()),
            Value::Bool(value) => Ok(Toml::Boolean(value)),
            Value::Number(value) if value.is_i64() => {
                Ok(Toml::Integer(value.as_i64().unwrap_or_default()))
            }
            Value::Number(value) if value.is_u64() => {
                Err("An integer exceeds the signed TOML range".into())
            }
            Value::Number(value) => value
                .as_f64()
                .map(Toml::Float)
                .ok_or_else(|| "Invalid TOML number".into()),
            Value::String(value) => Ok(Toml::String(value)),
            Value::Array(values) => Ok(Toml::Array(
                values
                    .into_iter()
                    .map(|value| convert(value, depth + 1))
                    .collect::<Result<_, _>>()?,
            )),
            Value::Object(values) => Ok(Toml::Table(
                values
                    .into_iter()
                    .map(|(key, value)| Ok((key, convert(value, depth + 1)?)))
                    .collect::<Result<_, String>>()?,
            )),
        }
    }
    if !value.is_object() {
        return Err("A TOML document requires a root object".into());
    }
    toml::to_string_pretty(&convert(value, 0)?).map_err(describe)
}

fn validate_headers(headers: &csv::StringRecord) -> Result<(), String> {
    let mut names = HashSet::new();
    if headers.is_empty()
        || headers
            .iter()
            .any(|name| name.is_empty() || !names.insert(name))
    {
        return Err("CSV requires nonempty, unique column names".into());
    }
    Ok(())
}

fn read_csv(text: &str, ctx: &Context<'_>) -> Result<Value, String> {
    validate_csv_syntax(text)?;
    let mut reader = csv::Reader::from_reader(text.as_bytes());
    let headers = reader.headers().map_err(describe)?.clone();
    validate_headers(&headers)?;
    let mut rows = Vec::new();
    for record in reader.records() {
        ctx.check_cancelled()?;
        let record = record.map_err(describe)?;
        rows.push(Value::Object(
            headers
                .iter()
                .zip(record.iter())
                .map(|(name, value)| (name.to_owned(), value.into()))
                .collect(),
        ));
        if rows.len() * headers.len() > 250_000 {
            return Err("CSV exceeds 250,000 cells".into());
        }
    }
    if rows.is_empty() {
        return Err("A header-only CSV cannot be represented as an array of records without losing its headers".into());
    }
    Ok(Value::Array(rows))
}

// The CSV deserializer deliberately recovers from malformed quotation. Reject
// those inputs before converting them into a format that would hide the issue.
fn validate_csv_syntax(text: &str) -> Result<(), String> {
    #[derive(Clone, Copy)]
    enum Field {
        Start,
        Bare,
        Quoted,
        Closed,
    }
    let mut field = Field::Start;
    for byte in text.bytes() {
        field = match (field, byte) {
            (Field::Start, b'"') | (Field::Closed, b'"') => Field::Quoted,
            (Field::Quoted, b'"') => Field::Closed,
            (Field::Quoted, _) => Field::Quoted,
            (_, b',' | b'\n' | b'\r') => Field::Start,
            (Field::Bare, b'"') | (Field::Closed, _) => {
                return Err("CSV contains a malformed quoted field".into());
            }
            _ => Field::Bare,
        };
    }
    if matches!(field, Field::Quoted) {
        return Err("CSV ends inside a quoted field".into());
    }
    Ok(())
}

fn write_csv(data: &Value, ctx: &Context<'_>) -> Result<Vec<u8>, String> {
    let rows = data
        .as_array()
        .ok_or("CSV conversion requires an array of objects")?;
    let first = rows
        .first()
        .and_then(Value::as_object)
        .filter(|row| !row.is_empty())
        .ok_or("CSV conversion requires a nonempty array of nonempty objects")?;
    if first.keys().any(String::is_empty) {
        return Err("CSV columns must have names".into());
    }
    let keys = first.keys().collect::<Vec<_>>();
    let mut writer = csv::Writer::from_writer(Vec::new());
    writer
        .write_record(keys.iter().copied())
        .map_err(describe)?;
    for row in rows {
        ctx.check_cancelled()?;
        let row = row
            .as_object()
            .filter(|row| row.len() == keys.len())
            .ok_or("All CSV rows must contain the same columns")?;
        let values = keys
            .iter()
            .map(|key| {
                row.get(*key)
                    .and_then(Value::as_str)
                    .ok_or("CSV requires matching columns containing only strings")
            })
            .collect::<Result<Vec<_>, _>>()?;
        writer.write_record(values).map_err(describe)?;
    }
    writer.into_inner().map_err(describe)
}

fn xml_document(text: &str) -> Result<roxmltree::Document<'_>, String> {
    roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: MAX_XML_NODES,
            ..Default::default()
        },
    )
    .map_err(describe)
}

fn normalize_xml_declaration(mut text: String) -> Result<String, String> {
    if text.starts_with("<?xml ")
        || text.starts_with("<?xml\t")
        || text.starts_with("<?xml\n")
        || text.starts_with("<?xml\r")
    {
        let end = text.find("?>").ok_or("Invalid XML declaration")? + 2;
        let declaration = &text[..end];
        if let Some(start) = declaration.find("encoding") {
            let open = declaration[start..]
                .find(['\'', '"'])
                .ok_or("Invalid XML encoding declaration")?
                + start;
            let delimiter = declaration.as_bytes()[open] as char;
            let end = declaration[open + 1..]
                .find(delimiter)
                .ok_or("Invalid XML encoding declaration")?
                + open
                + 1;
            text.replace_range(open + 1..end, "UTF-8");
        }
    }
    Ok(text)
}

fn read_xml(text: &str, allow_tree: bool) -> Result<Value, String> {
    let doc = xml_document(text)?;
    let root = doc.root_element();
    if root.tag_name().name() == "converterlab"
        && root.tag_name().namespace().is_none()
        && root.attribute("data-model") == Some("1")
    {
        let child = single_element(root)?;
        if root.attributes().len() != 1 {
            return Err("Unexpected attribute in typed XML root".into());
        }
        return read_typed(child, 0);
    }
    if !allow_tree {
        return Err("Confirm the ordered XML tree mapping before converting arbitrary XML".into());
    }
    fn tree(node: roxmltree::Node<'_, '_>, depth: usize) -> Result<Value, String> {
        depth_ok(depth)?;
        match node.node_type() {
            roxmltree::NodeType::Root => Ok(
                json!({ "xml": node.children().map(|child| tree(child, depth + 1)).collect::<Result<Vec<_>, _>>()? }),
            ),
            roxmltree::NodeType::Element => {
                if node.attributes().len() > 128 || node.namespaces().take(129).count() > 128 {
                    return Err("XML exceeds the per-element attribute or namespace limit".into());
                }
                let attr = node.attributes().map(|attr| json!({"name":attr.name(),"namespace":attr.namespace(),"value":attr.value()})).collect::<Vec<_>>();
                let namespaces = node
                    .namespaces()
                    .filter(|ns| {
                        node.parent_element()
                            .and_then(|parent| parent.lookup_namespace_uri(ns.name()))
                            != Some(ns.uri())
                    })
                    .map(|ns| json!({"prefix":ns.name(),"uri":ns.uri()}))
                    .collect::<Vec<_>>();
                let children = node
                    .children()
                    .map(|child| tree(child, depth + 1))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(
                    json!({"name":node.tag_name().name(),"namespace":node.tag_name().namespace(),"namespaces":namespaces,"attributes":attr,"content":children}),
                )
            }
            roxmltree::NodeType::Text => Ok(json!({"text":node.text()})),
            roxmltree::NodeType::Comment => Ok(json!({"comment":node.text()})),
            roxmltree::NodeType::PI => {
                let instruction = node.pi().ok_or("Invalid processing instruction")?;
                Ok(json!({"instruction":instruction.target,"value":instruction.value}))
            }
        }
    }
    tree(doc.root(), 0)
}

fn single_element<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
) -> Result<roxmltree::Node<'a, 'input>, String> {
    let mut children = element_children(node)?;
    let Some(child) = children.next() else {
        return Err("Typed XML requires one value".into());
    };
    if children.next().is_some() {
        return Err("Typed XML requires one value".into());
    }
    Ok(child)
}

fn element_children<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
) -> Result<impl Iterator<Item = roxmltree::Node<'a, 'input>>, String> {
    if node.children().any(|child| {
        !child.is_element()
            && !child
                .text()
                .is_some_and(|text| child.is_text() && text.trim().is_empty())
    }) {
        return Err("Unexpected typed XML content".into());
    }
    Ok(node.children().filter(roxmltree::Node::is_element))
}

fn read_typed(node: roxmltree::Node<'_, '_>, depth: usize) -> Result<Value, String> {
    depth_ok(depth)?;
    if node.tag_name().namespace().is_some() || node.attributes().len() != 0 {
        return Err("Unexpected typed XML namespace or attribute".into());
    }
    let scalar = || {
        if !node.children().all(|child| child.is_text()) {
            return Err("Invalid text in typed XML value");
        }
        Ok(node
            .children()
            .filter_map(|child| child.text())
            .collect::<String>())
    };
    match node.tag_name().name() {
        "null" if node.first_child().is_none() => Ok(Value::Null),
        "string" => Ok(scalar()?.into()),
        "boolean" => scalar()?.parse::<bool>().map(Value::Bool).map_err(describe),
        "number" => serde_json::from_str::<serde_json::Number>(&scalar()?)
            .map(Value::Number)
            .map_err(describe),
        "array" => Ok(Value::Array(
            element_children(node)?
                .map(|child| read_typed(child, depth + 1))
                .collect::<Result<_, _>>()?,
        )),
        "object" => {
            let mut values = Map::new();
            for entry in element_children(node)? {
                if !entry.has_tag_name("entry")
                    || entry.attributes().len() != 1
                    || entry.tag_name().namespace().is_some()
                {
                    return Err("Invalid typed XML object entry".into());
                }
                let key = entry
                    .attribute("name")
                    .ok_or("Typed XML object entry lacks a name")?;
                let value = read_typed(single_element(entry)?, depth + 1)?;
                if values.insert(key.to_owned(), value).is_some() {
                    return Err("Repeated typed XML object key".into());
                }
            }
            Ok(Value::Object(values))
        }
        _ => Err("Unrecognized or invalid typed XML value".into()),
    }
}

fn write_xml(data: &Value) -> Result<String, String> {
    fn escape(value: &str) -> Result<String, String> {
        if value.chars().any(|c| !matches!(c, '\u{9}' | '\u{a}' | '\u{d}' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')) {
            return Err("A string contains characters XML 1.0 cannot represent".into());
        }
        Ok(quick_xml::escape::escape(value)
            .replace('\t', "&#9;")
            .replace('\n', "&#10;")
            .replace('\r', "&#13;"))
    }
    fn write_value(out: &mut String, value: &Value, depth: usize) -> Result<(), String> {
        depth_ok(depth)?;
        match value {
            Value::Null => out.push_str("<null/>"),
            Value::Bool(value) => {
                out.push_str("<boolean>");
                out.push_str(if *value { "true" } else { "false" });
                out.push_str("</boolean>");
            }
            Value::Number(value) => {
                out.push_str("<number>");
                out.push_str(&value.to_string());
                out.push_str("</number>");
            }
            Value::String(value) => {
                out.push_str("<string>");
                out.push_str(&escape(value)?);
                out.push_str("</string>");
            }
            Value::Array(values) => {
                out.push_str("<array>");
                for value in values {
                    write_value(out, value, depth + 1)?;
                }
                out.push_str("</array>");
            }
            Value::Object(values) => {
                out.push_str("<object>");
                for (name, value) in values {
                    out.push_str("<entry name=\"");
                    out.push_str(&escape(name)?);
                    out.push_str("\">");
                    write_value(out, value, depth + 1)?;
                    out.push_str("</entry>");
                }
                out.push_str("</object>");
            }
        }
        Ok(())
    }
    let mut output =
        String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<converterlab data-model=\"1\">");
    write_value(&mut output, data, 0)?;
    output.push_str("</converterlab>\n");
    let _ = xml_document(&output)?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_xml_round_trip() {
        let value = json!({"a\t<\n⛅": [true, null, 17, -0.625, {"text":"\r\nİstanbul & < "}]});
        let xml = write_xml(&value).unwrap();
        assert_eq!(read_xml(&xml, false).unwrap(), value);
    }

    #[test]
    fn guards_ambiguous_structures() {
        assert!(strict_json(r#"{"x":1,"x":2}"#).is_err());
        assert!(strict_json("18446744073709551616").is_err());
        assert!(write_toml(json!({"name":null})).is_err());
        assert!(read_xml("<a>hi<b/>there</a>", false).is_err());
        let mapped = read_xml("<a>hi<b/>there</a>", true).unwrap();
        assert_eq!(mapped["xml"][0]["content"][2]["text"], "there");
        assert!(xml_document("<!DOCTYPE root><root/>").is_err());
    }

    #[test]
    fn csv_preserves_quoted_fields_and_rejects_inconsistent_data() {
        let temporary = tempfile::tempdir().unwrap();
        let source = temporary.path().join("input.csv");
        let output = temporary.path().join("çıktı.json");
        std::fs::write(&source, "şehir,posta\n\"Erzurum, Türkiye\",00100\n").unwrap();
        let context = Context {
            source: &source,
            destination: &output,
            input: "csv",
            output: "json",
            options: &Map::new(),
            cancelled: &std::sync::atomic::AtomicBool::new(false),
            report: &|_| {},
        };
        convert(&context).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&std::fs::read(&output).unwrap()).unwrap(),
            json!([{"şehir": "Erzurum, Türkiye", "posta": "00100"}])
        );
        assert!(validate_csv_syntax("a,b\n\"closed\"extra,b").is_err());
        assert!(validate_csv_syntax("a,b\n\"unclosed,b").is_err());
        assert!(write_csv(&json!([{"x":{"nested":true}}]), &context).is_err());
    }
}
