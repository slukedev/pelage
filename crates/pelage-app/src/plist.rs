//! XML property lists, written with keys sorted so output is stable.

use crate::escape;
use std::collections::BTreeMap;

/// A property list value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `<string>`.
    String(String),
    /// `<true/>` or `<false/>`.
    Bool(bool),
    /// `<integer>`.
    Integer(i64),
    /// `<array>`.
    Array(Vec<Value>),
    /// `<dict>`, keys sorted.
    Dict(Dict),
}

/// A `<dict>`.
pub type Dict = BTreeMap<String, Value>;

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self::String(text.to_string())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Self::String(text)
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<Dict> for Value {
    fn from(dict: Dict) -> Self {
        Self::Dict(dict)
    }
}

impl<T: Into<Value>> From<Vec<T>> for Value {
    fn from(values: Vec<T>) -> Self {
        Self::Array(values.into_iter().map(Into::into).collect())
    }
}

/// Inserts `key` = `value` into `dict`.
pub fn set(dict: &mut Dict, key: &str, value: impl Into<Value>) {
    dict.insert(key.to_string(), value.into());
}

/// Writes a complete XML plist document with a dictionary at the root.
pub fn to_xml(root: &Dict) -> String {
    let mut out = String::from(concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
        "<plist version=\"1.0\">\n",
    ));
    write_value(&mut out, &Value::Dict(root.clone()), 0);
    out.push_str("</plist>\n");
    out
}

fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push('\t');
    }
}

fn write_value(out: &mut String, value: &Value, depth: usize) {
    indent(out, depth);
    match value {
        Value::String(text) => {
            out.push_str("<string>");
            out.push_str(&escape::xml(text));
            out.push_str("</string>\n");
        }
        Value::Bool(true) => out.push_str("<true/>\n"),
        Value::Bool(false) => out.push_str("<false/>\n"),
        Value::Integer(n) => out.push_str(&format!("<integer>{n}</integer>\n")),
        Value::Array(values) if values.is_empty() => out.push_str("<array/>\n"),
        Value::Array(values) => {
            out.push_str("<array>\n");
            for value in values {
                write_value(out, value, depth + 1);
            }
            indent(out, depth);
            out.push_str("</array>\n");
        }
        Value::Dict(dict) if dict.is_empty() => out.push_str("<dict/>\n"),
        Value::Dict(dict) => {
            out.push_str("<dict>\n");
            for (key, value) in dict {
                indent(out, depth + 1);
                out.push_str("<key>");
                out.push_str(&escape::xml(key));
                out.push_str("</key>\n");
                write_value(out, value, depth + 1);
            }
            indent(out, depth);
            out.push_str("</dict>\n");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_sorted_and_values_typed() {
        let mut root = Dict::new();
        set(&mut root, "b", true);
        set(&mut root, "a", "x");
        root.insert("c".into(), Value::Integer(3));
        let xml = to_xml(&root);
        assert!(xml.contains("\t<key>a</key>\n\t<string>x</string>\n\t<key>b</key>\n\t<true/>\n\t<key>c</key>\n\t<integer>3</integer>\n"), "{xml}");
    }

    #[test]
    fn empty_containers_are_self_closing() {
        let mut root = Dict::new();
        set(&mut root, "d", Dict::new());
        set(&mut root, "a", Vec::<String>::new());
        let xml = to_xml(&root);
        assert!(xml.contains("<dict/>") && xml.contains("<array/>"), "{xml}");
    }

    #[test]
    fn strings_are_escaped() {
        let mut root = Dict::new();
        set(&mut root, "k", "</string><key>x</key>&");
        let xml = to_xml(&root);
        assert!(
            xml.contains("<string>&lt;/string&gt;&lt;key&gt;x&lt;/key&gt;&amp;</string>"),
            "{xml}"
        );
    }

    #[test]
    fn document_has_the_apple_doctype() {
        assert!(
            to_xml(&Dict::new())
                .starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist")
        );
    }
}
