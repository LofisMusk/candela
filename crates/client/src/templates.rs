//! Templates of indicators and drawing styles (`docs/api-templates.md`). Clients
//! keep no copy: read the list when it is shown.

use candela_model::TimestampMs;
use reqwest::Method;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::http::Request;
use crate::{Client, Result, random};

/// An indicator template in the list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct IndicatorTemplateSummary {
    /// Id.
    pub id: String,
    /// Name.
    pub name: String,
    /// Its version, for the next write.
    pub version: i64,
    /// Number of indicators.
    pub count: u32,
    /// UTC ms.
    pub updated_at: TimestampMs,
}

/// An indicator template.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct IndicatorTemplate {
    /// Id.
    pub id: String,
    /// Name.
    pub name: String,
    /// Its version, for the next write.
    pub version: i64,
    /// UTC ms.
    pub updated_at: TimestampMs,
    /// The indicators in drawing order, as documented under "Document". Skip
    /// kinds the app does not know.
    pub indicators: Vec<Value>,
}

/// A drawing template: a named style for one kind of drawing.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DrawingTemplate {
    /// Id.
    pub id: String,
    /// The kind of drawing, e.g. `trend_line`.
    pub kind: String,
    /// Name.
    pub name: String,
    /// Its version, for the next write.
    pub version: i64,
    /// UTC ms.
    pub updated_at: TimestampMs,
    /// `{ style, position? }`; what is absent is the kind's default.
    pub settings: Value,
}

#[derive(Deserialize)]
struct List<T> {
    templates: Vec<T>,
}

const INDICATORS: &str = "indicator-templates";
const DRAWINGS: &str = "drawing-templates";

impl Client {
    /// The user's indicator templates, by name.
    pub async fn indicator_templates(&self) -> Result<Vec<IndicatorTemplateSummary>> {
        let list: List<_> = self.fetch(Request::get(&[INDICATORS])).await?;
        Ok(list.templates)
    }

    /// One indicator template with its indicators.
    pub async fn indicator_template(&self, template: String) -> Result<IndicatorTemplate> {
        self.fetch(Request::get(&[INDICATORS, &template])).await
    }

    /// Saves a new indicator template.
    pub async fn create_indicator_template(
        &self,
        name: String,
        indicators: Vec<Value>,
    ) -> Result<IndicatorTemplate> {
        let fields = [("name", name.into()), ("indicators", indicators.into())];
        self.put(INDICATORS, &random::id()?, 0, fields).await
    }

    /// Renames an indicator template or, with `indicators`, overwrites it.
    /// `VersionConflict`: it was changed elsewhere, read the list again.
    pub async fn update_indicator_template(
        &self,
        template: String,
        version: i64,
        name: String,
        indicators: Option<Vec<Value>>,
    ) -> Result<IndicatorTemplate> {
        let mut fields = vec![("name", Value::from(name))];
        fields.extend(indicators.map(|i| ("indicators", i.into())));
        self.put(INDICATORS, &template, version, fields).await
    }

    /// Deletes an indicator template.
    pub async fn delete_indicator_template(&self, template: String, version: i64) -> Result<()> {
        self.delete(INDICATORS, &template, version).await
    }

    /// The user's drawing templates by name, or those for one kind of drawing.
    pub async fn drawing_templates(&self, kind: Option<String>) -> Result<Vec<DrawingTemplate>> {
        let req = Request::get(&[DRAWINGS]).query_opt("kind", kind);
        Ok(self.fetch::<List<_>>(req).await?.templates)
    }

    /// Saves a new drawing template.
    pub async fn create_drawing_template(
        &self,
        kind: String,
        name: String,
        settings: Value,
    ) -> Result<DrawingTemplate> {
        let fields = [
            ("kind", kind.into()),
            ("name", name.into()),
            ("settings", settings),
        ];
        self.put(DRAWINGS, &random::id()?, 0, fields).await
    }

    /// Renames a drawing template or, with `settings`, overwrites it.
    pub async fn update_drawing_template(
        &self,
        template: String,
        version: i64,
        name: String,
        settings: Option<Value>,
    ) -> Result<DrawingTemplate> {
        let mut fields = vec![("name", Value::from(name))];
        fields.extend(settings.map(|s| ("settings", s)));
        self.put(DRAWINGS, &template, version, fields).await
    }

    /// Deletes a drawing template.
    pub async fn delete_drawing_template(&self, template: String, version: i64) -> Result<()> {
        self.delete(DRAWINGS, &template, version).await
    }

    async fn put<T: DeserializeOwned>(
        &self,
        list: &str,
        id: &str,
        version: i64,
        fields: impl IntoIterator<Item = (&'static str, Value)>,
    ) -> Result<T> {
        let body: Map<String, Value> = fields
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect();
        let req = Request::new(Method::PUT, &[list, id]).if_match(version);
        self.fetch(req.json(&body)?).await
    }

    async fn delete(&self, list: &str, id: &str, version: i64) -> Result<()> {
        self.call(Request::new(Method::DELETE, &[list, id]).if_match(version))
            .await?;
        Ok(())
    }
}
