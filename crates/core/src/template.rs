//! `{name}` placeholders in procedure text. `{{` and `}}` stand for literal
//! braces. An unknown name is an error, never empty text.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Variable {
    Train,
    TargetBuild,
    ToolboxName,
    ToolboxVersion,
    MapVersion,
    ToolboxLabel,
    FirmwareLabel,
    MapsLabel,
    ExtrasLabel,
}

impl Variable {
    pub const ALL: [Variable; 9] = [
        Self::Train,
        Self::TargetBuild,
        Self::ToolboxName,
        Self::ToolboxVersion,
        Self::MapVersion,
        Self::ToolboxLabel,
        Self::FirmwareLabel,
        Self::MapsLabel,
        Self::ExtrasLabel,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Train => "train",
            Self::TargetBuild => "target_build",
            Self::ToolboxName => "toolbox_name",
            Self::ToolboxVersion => "toolbox_version",
            Self::MapVersion => "map_version",
            Self::ToolboxLabel => "toolbox_label",
            Self::FirmwareLabel => "firmware_label",
            Self::MapsLabel => "maps_label",
            Self::ExtrasLabel => "extras_label",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TemplateError {
    #[error("`{{` at byte {0} is not closed")]
    Unclosed(usize),
    #[error("`}}` at byte {0} has no opening brace")]
    StrayClose(usize),
    #[error("unknown variable `{0}`")]
    Unknown(String),
    #[error("variable `{}` has no value for this recipe", .0.name())]
    Unavailable(Variable),
}

enum Piece<'a> {
    Text(&'a str),
    Variable(Variable),
}

fn parse(text: &str) -> Result<Vec<Piece<'_>>, TemplateError> {
    let mut pieces = Vec::new();
    let mut rest = text;
    let mut offset = 0;
    while let Some(i) = rest.find(['{', '}']) {
        pieces.push(Piece::Text(&rest[..i]));
        let after = &rest[i + 1..];
        let at = offset + i;
        let consumed = if rest[i..].starts_with("{{") {
            pieces.push(Piece::Text("{"));
            2
        } else if rest[i..].starts_with("}}") {
            pieces.push(Piece::Text("}"));
            2
        } else if rest[i..].starts_with('}') {
            return Err(TemplateError::StrayClose(at));
        } else {
            let end = after.find('}').ok_or(TemplateError::Unclosed(at))?;
            let name = &after[..end];
            if name.contains('{') {
                return Err(TemplateError::Unclosed(at));
            }
            let variable =
                Variable::from_name(name).ok_or_else(|| TemplateError::Unknown(name.to_owned()))?;
            pieces.push(Piece::Variable(variable));
            end + 2
        };
        rest = &rest[i + consumed..];
        offset = at + consumed;
    }
    pieces.push(Piece::Text(rest));
    Ok(pieces)
}

pub fn variables(text: &str) -> Result<BTreeSet<Variable>, TemplateError> {
    Ok(parse(text)?
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Variable(v) => Some(v),
            Piece::Text(_) => None,
        })
        .collect())
}

pub fn fill(
    text: &str,
    value: impl Fn(Variable) -> Option<String>,
) -> Result<String, TemplateError> {
    let mut out = String::with_capacity(text.len());
    for piece in parse(text)? {
        match piece {
            Piece::Text(s) => out.push_str(s),
            Piece::Variable(v) => out.push_str(&value(v).ok_or(TemplateError::Unavailable(v))?),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(v: Variable) -> Option<String> {
        match v {
            Variable::Train => Some("MHI2_ER_XXX00_P0100".to_owned()),
            Variable::FirmwareLabel => Some("VAGFIX_FW".to_owned()),
            _ => None,
        }
    }

    #[test]
    fn fills_variables_and_escapes() {
        assert_eq!(
            fill("Train {train} on {firmware_label}.", values).unwrap(),
            "Train MHI2_ER_XXX00_P0100 on VAGFIX_FW."
        );
        assert_eq!(fill("{{train}} {{", values).unwrap(), "{train} {");
        assert_eq!(fill("a }} b", values).unwrap(), "a } b");
        assert_eq!(fill("", values).unwrap(), "");
        assert_eq!(
            fill("Ім'я {train}", values).unwrap(),
            "Ім'я MHI2_ER_XXX00_P0100"
        );
    }

    #[test]
    fn unknown_and_unavailable_variables_are_errors() {
        assert_eq!(
            fill("{toolbox}", values),
            Err(TemplateError::Unknown("toolbox".to_owned()))
        );
        assert_eq!(
            fill("{target_build}", values),
            Err(TemplateError::Unavailable(Variable::TargetBuild))
        );
        assert_eq!(
            fill("{}", values),
            Err(TemplateError::Unknown(String::new()))
        );
    }

    #[test]
    fn malformed_braces_are_errors() {
        assert_eq!(fill("ab {train", values), Err(TemplateError::Unclosed(3)));
        assert_eq!(fill("{tra{in}", values), Err(TemplateError::Unclosed(0)));
        assert_eq!(fill("x } y", values), Err(TemplateError::StrayClose(2)));
    }

    #[test]
    fn lists_variables() {
        let found = variables("{train} {map_version} {train} {{maps_label}}").unwrap();
        assert_eq!(
            found.into_iter().collect::<Vec<_>>(),
            [Variable::Train, Variable::MapVersion]
        );
    }

    #[test]
    fn names_round_trip() {
        for v in Variable::ALL {
            assert_eq!(Variable::from_name(v.name()), Some(v));
        }
    }
}
