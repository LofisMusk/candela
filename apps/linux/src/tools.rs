//! The drawing tools and chart types the toolbars offer. The lists are in `generated.rs`.

use candela_chart::ToolKind;

use crate::generated::{CHART_TYPES, TOOL_GROUPS};

/// One toolbar button with its flyout.
#[derive(Debug)]
pub struct ToolGroup {
    pub label: &'static str,
    pub sections: &'static [ToolSection],
}

/// Tools under one heading of a flyout.
#[derive(Debug)]
pub struct ToolSection {
    pub label: &'static str,
    pub tools: &'static [Tool],
}

/// A drawing tool.
#[derive(Debug, PartialEq)]
pub struct Tool {
    /// Name in the chart engine ([`ToolKind::parse`]).
    pub id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    /// As in docs/keybindings.md, or empty.
    pub shortcut: &'static str,
}

/// A chart type.
#[derive(Debug, PartialEq)]
pub struct ChartTypeInfo {
    /// The `type` in the JSON form of [`candela_chart::ChartType`].
    pub id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
}

impl ToolGroup {
    /// All tools of the group.
    pub fn tools(&self) -> impl Iterator<Item = &'static Tool> {
        self.sections.iter().flat_map(|s| s.tools)
    }
}

/// The tool with this engine name.
pub fn tool(kind: ToolKind) -> Option<&'static Tool> {
    let id = kind.as_str();
    TOOL_GROUPS
        .iter()
        .flat_map(ToolGroup::tools)
        .find(|t| t.id == id)
}

/// The chart type with this id, candles for an unknown one.
pub fn chart_type(id: &str) -> (&'static ChartTypeInfo, candela_chart::ChartType) {
    let all = || CHART_TYPES.iter().copied().flatten();
    let info = all().find(|t| t.id == id).unwrap_or(&CHART_TYPES[0][0]);
    let json = serde_json::json!({ "type": info.id });
    (info, serde_json::from_value(json).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn the_engine_knows_every_tool_and_chart_type() {
        for t in TOOL_GROUPS.iter().flat_map(ToolGroup::tools) {
            let kind = ToolKind::parse(t.id).unwrap_or_else(|| panic!("{}", t.id));
            assert_eq!(tool(kind), Some(t));
        }
        for t in CHART_TYPES.iter().copied().flatten() {
            let (info, parsed) = chart_type(t.id);
            assert_eq!(info, t);
            let json = serde_json::to_value(parsed).unwrap();
            assert_eq!(json["type"], t.id);
        }
        assert_eq!(chart_type("nonsense").0.id, "candles");
    }
}
