use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::parsers;

/// Detected input representation before normalization to JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceFormat {
    Json,
    Json5,
    TableTsv,
    TableCsv,
    KeyValue,
    QueryString,
    PlainText,
}

impl SourceFormat {
    pub fn display_label(self) -> &'static str {
        match self {
            Self::Json => "JSON",
            Self::Json5 => "JSON5",
            Self::TableTsv => "TSV Table",
            Self::TableCsv => "CSV Table",
            Self::KeyValue => "Key-Value",
            Self::QueryString => "Query String",
            Self::PlainText => "Plain Text",
        }
    }
}

/// Output of the heuristic conversion pipeline.
#[derive(Debug, Clone, PartialEq)]
pub struct ConvertResult {
    pub source_format: SourceFormat,
    /// Parsed JSON value when the input matched a structured parser; `None` when the original
    /// text is preserved verbatim for direct editing in the panel.
    pub value: Option<Value>,
    pub formatted: String,
    pub repaired_newlines: bool,
}

/// Convert arbitrary text into canonical formatted JSON using the heuristic parser chain.
///
/// When the input does not match any structured format (such as malformed JSON or plain text),
/// the raw input is preserved verbatim (`value: None`, `source_format: PlainText`) so users can
/// inspect syntax diagnostics and edit it directly in the panel.
pub fn convert_to_json(input: &str) -> ConvertResult {
    let parsed = if let Some(res) = parsers::json_loose::try_parse_detailed(input) {
        Some((res.source_format, res.value, res.repaired_newlines))
    } else {
        parsers::table::try_parse(input)
            .or_else(|| parsers::kv::try_parse(input))
            .or_else(|| parsers::query::try_parse(input))
            .map(|(fmt, val)| (fmt, val, false))
    };

    if let Some((source_format, value, repaired_newlines)) = parsed {
        let formatted = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_string());
        ConvertResult {
            source_format,
            value: Some(value),
            formatted,
            repaired_newlines,
        }
    } else {
        ConvertResult {
            source_format: SourceFormat::PlainText,
            value: None,
            formatted: input.to_string(),
            repaired_newlines: false,
        }
    }
}
