use std::collections::HashSet;

use chrono::NaiveDate;
use thiserror::Error;
use toml_edit::{DocumentMut, Table};

use crate::definition::AgentDefinition;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinTable {
    pub app: String,
    pub verified: BuiltinVerification,
    pub skills: Vec<BuiltinEntry>,
    pub subagents: Vec<BuiltinEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinVerification {
    pub version: String,
    pub date: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinEntry {
    pub name: String,
    pub description: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinSourceDefinition {
    pub system_skills_dir: Option<&'static str>,
    pub plugins: Option<PluginLayoutDefinition>,
    pub static_table: Option<&'static str>,
}

impl BuiltinSourceDefinition {
    pub const EMPTY: Self = Self {
        system_skills_dir: None,
        plugins: None,
        static_table: None,
    };

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.system_skills_dir.is_none() && self.plugins.is_none() && self.static_table.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PluginLayoutDefinition {
    pub root: &'static str,
    pub manifest: &'static str,
    pub marketplace_versioned: bool,
    pub skills: &'static [&'static str],
    pub agents: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum BuiltinField {
    #[error("app")]
    App,
    #[error("verified")]
    Verified,
    #[error("version")]
    Version,
    #[error("date")]
    Date,
    #[error("source")]
    Source,
    #[error("name")]
    Name,
    #[error("description")]
    Description,
    #[error("note")]
    Note,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum BuiltinFieldIssue {
    #[error("missing")]
    Missing,
    #[error("empty")]
    Empty,
    #[error("wrong type")]
    WrongType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum BuiltinGroup {
    #[error("skills")]
    Skills,
    #[error("subagents")]
    Subagents,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BuiltinTableError {
    #[error("builtin table is not valid TOML: {0}")]
    Toml(String),
    #[error("builtin table field {field} is {issue}")]
    Field {
        field: BuiltinField,
        issue: BuiltinFieldIssue,
    },
    #[error("builtin table app is {actual}")]
    AppMismatch { actual: String },
    #[error("builtin table date is not a real YYYY-MM-DD date: {0}")]
    Date(String),
    #[error("builtin table source is not a valid URL: {0}")]
    SourceUrl(String),
    #[error("builtin table {0} is not an array of tables")]
    Group(BuiltinGroup),
    #[error("builtin table has duplicate {group} name {name:?}")]
    DuplicateName { group: BuiltinGroup, name: String },
}

pub fn parse_builtin_table(
    agent: &AgentDefinition,
    text: &str,
) -> Result<BuiltinTable, BuiltinTableError> {
    let document = text
        .parse::<DocumentMut>()
        .map_err(|error| BuiltinTableError::Toml(error.to_string()))?;
    let root = document.as_table();

    let app = required_string(root, "app", BuiltinField::App)?;
    if app != agent.identity.cli_name {
        return Err(BuiltinTableError::AppMismatch {
            actual: app.to_owned(),
        });
    }

    let verified = verified_table(root)?;
    let version = required_string(verified, "version", BuiltinField::Version)?;
    let date = required_string(verified, "date", BuiltinField::Date)?;
    validate_date(date)?;
    let source = required_string(verified, "source", BuiltinField::Source)?;
    validate_source_url(source)?;

    Ok(BuiltinTable {
        app: app.to_owned(),
        verified: BuiltinVerification {
            version: version.to_owned(),
            date: date.to_owned(),
            source: source.to_owned(),
        },
        skills: parse_entries(root, "skills", BuiltinGroup::Skills)?,
        subagents: parse_entries(root, "subagents", BuiltinGroup::Subagents)?,
    })
}

fn required_string<'a>(
    table: &'a Table,
    key: &'static str,
    field: BuiltinField,
) -> Result<&'a str, BuiltinTableError> {
    let value = table
        .get(key)
        .ok_or(missing(field))?
        .as_str()
        .ok_or(field_issue(field, BuiltinFieldIssue::WrongType))?;
    if value.is_empty() {
        return Err(field_issue(field, BuiltinFieldIssue::Empty));
    }
    Ok(value)
}

fn optional_string(
    table: &Table,
    field: BuiltinField,
) -> Result<Option<String>, BuiltinTableError> {
    table
        .get("note")
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or(field_issue(field, BuiltinFieldIssue::WrongType))
        })
        .transpose()
}

fn verified_table(root: &Table) -> Result<&Table, BuiltinTableError> {
    root.get("verified")
        .ok_or(missing(BuiltinField::Verified))?
        .as_table()
        .ok_or(field_issue(
            BuiltinField::Verified,
            BuiltinFieldIssue::WrongType,
        ))
}

fn parse_entries(
    root: &Table,
    key: &'static str,
    group: BuiltinGroup,
) -> Result<Vec<BuiltinEntry>, BuiltinTableError> {
    let Some(rows) = root.get(key) else {
        return Ok(Vec::new());
    };
    let rows = rows
        .as_array_of_tables()
        .ok_or(BuiltinTableError::Group(group))?;

    let mut entries = Vec::with_capacity(rows.len());
    let mut names = HashSet::with_capacity(rows.len());
    for row in rows {
        let name = required_string(row, "name", BuiltinField::Name)?.to_owned();
        if !names.insert(name.clone()) {
            return Err(BuiltinTableError::DuplicateName { group, name });
        }
        entries.push(BuiltinEntry {
            name,
            description: required_string(row, "description", BuiltinField::Description)?.to_owned(),
            note: optional_string(row, BuiltinField::Note)?,
        });
    }
    Ok(entries)
}

const fn missing(field: BuiltinField) -> BuiltinTableError {
    field_issue(field, BuiltinFieldIssue::Missing)
}

const fn field_issue(field: BuiltinField, issue: BuiltinFieldIssue) -> BuiltinTableError {
    BuiltinTableError::Field { field, issue }
}

fn validate_date(actual: &str) -> Result<(), BuiltinTableError> {
    let bytes = actual.as_bytes();
    let valid_shape = bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        });
    if valid_shape && NaiveDate::parse_from_str(actual, "%Y-%m-%d").is_ok() {
        Ok(())
    } else {
        Err(BuiltinTableError::Date(actual.to_owned()))
    }
}

fn validate_source_url(actual: &str) -> Result<(), BuiltinTableError> {
    let invalid = || BuiltinTableError::SourceUrl(actual.to_owned());
    let Some((scheme, rest)) = actual.split_once("://") else {
        return Err(invalid());
    };
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return Err(invalid());
    }

    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty()
        || actual.chars().any(|character| {
            character.is_whitespace() || character.is_control() || character == '\\'
        })
    {
        return Err(invalid());
    }
    Ok(())
}
