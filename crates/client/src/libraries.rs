//! Pine libraries and community scripts (`docs/api-scripts.md`). The user's own
//! scripts are synced: `sync/scripts.rs`.

use candela_model::TimestampMs;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::http::Request;
use crate::{Client, Error, Result};

/// What a script declares itself to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScriptKind {
    /// `indicator()`, or no declaration.
    Indicator,
    /// `strategy()`.
    Strategy,
    /// `library()`.
    Library,
}

/// Something a library offers.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LibraryExport {
    /// `function`, `method`, `type`, `enum` or `constant`.
    pub kind: String,
    /// Name.
    pub name: String,
    /// One line, e.g. `mid(float a, float b)`.
    pub signature: String,
    /// The author's description.
    pub doc: String,
}

/// A Pine library.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Library {
    /// Username of the owner.
    pub owner: String,
    /// Title.
    pub name: String,
    /// Every user of the server can import it.
    pub published: bool,
    /// Newest version; all of 1 to this one can be imported.
    pub latest_version: u32,
    /// The user owns it.
    pub mine: bool,
    /// UTC ms.
    pub updated_at: TimestampMs,
    /// What the newest version offers.
    pub exports: Vec<LibraryExport>,
}

/// A version in a library's history.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LibraryVersionSummary {
    /// Number.
    pub version: u32,
    /// UTC ms.
    pub created_at: TimestampMs,
    /// What it offers.
    pub exports: Vec<LibraryExport>,
}

/// A library with its versions, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LibraryDetail {
    /// The library.
    pub library: Library,
    /// Its versions.
    pub versions: Vec<LibraryVersionSummary>,
}

/// One version of a library. It never changes, so it may be cached for good.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LibraryVersion {
    /// Username of the owner.
    pub owner: String,
    /// Title.
    pub name: String,
    /// Number.
    pub version: u32,
    /// `owner/Name/version`, as after `import`.
    pub path: String,
    /// Source.
    pub source: String,
    /// UTC ms.
    pub created_at: TimestampMs,
    /// What it offers.
    pub exports: Vec<LibraryExport>,
}

/// The sources of a script's imports.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ResolvedLibraries {
    /// Libraries before those that import them.
    pub libraries: Vec<ResolvedLibrary>,
    /// Paths that cannot be imported.
    pub errors: Vec<UnresolvedLibrary>,
}

/// A library the engine needs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ResolvedLibrary {
    /// `owner/Name/version`.
    pub path: String,
    /// Source.
    pub source: String,
}

/// A path that cannot be imported.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UnresolvedLibrary {
    /// `owner/Name/version`.
    pub path: String,
    /// Why.
    pub message: String,
}

/// A script published to everyone on the server, without its source.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CommunityScriptSummary {
    /// Id.
    pub id: String,
    /// Title.
    pub title: String,
    /// Plain text with line breaks. Never show it as markup.
    pub description: String,
    /// The author's username.
    pub author: String,
    /// Indicator or strategy.
    pub kind: ScriptKind,
    /// Grows whenever the source changes.
    pub version: u32,
    /// UTC ms.
    pub created_at: TimestampMs,
    /// UTC ms.
    pub updated_at: TimestampMs,
    /// The user is the author.
    pub mine: bool,
    /// The author's own script; only the author sees it.
    pub script_id: Option<String>,
}

/// A script published to everyone on the server.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CommunityScript {
    /// Everything but the source.
    #[serde(flatten)]
    pub summary: CommunityScriptSummary,
    /// `false` only for the author, after unpublishing.
    pub published: bool,
    /// Source; empty when not published.
    pub source: String,
}

/// Which community scripts to list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommunityFilter {
    /// Text in the title, the description or the author's name.
    pub query: Option<String>,
    /// Only these ids (at most 100), e.g. to look for newer versions.
    pub ids: Option<Vec<String>>,
    /// Page size: 30 by default, at most 100.
    pub limit: Option<u32>,
    /// Scripts to skip.
    pub offset: Option<u32>,
}

/// A page of community scripts, last published first.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CommunityPage {
    /// The scripts.
    pub scripts: Vec<CommunityScriptSummary>,
    /// How many match in all.
    pub total: u64,
}

impl Client {
    /// Publishes the script's stored source as the next version of its library.
    /// `version` is that of the script: save it first.
    pub async fn publish_library(&self, script: String, version: i64) -> Result<LibraryVersion> {
        let path = ["scripts", &script, "library-versions"];
        self.fetch(Request::new(Method::POST, &path).if_match(version))
            .await
    }

    /// The user's libraries and the published ones of others.
    pub async fn libraries(&self) -> Result<Vec<Library>> {
        #[derive(Deserialize)]
        struct List {
            libraries: Vec<Library>,
        }
        let list: List = self.fetch(Request::get(&["libraries"])).await?;
        Ok(list.libraries)
    }

    /// One library with its versions.
    pub async fn library(&self, owner: String, name: String) -> Result<LibraryDetail> {
        self.fetch(Request::get(&["libraries", &owner, &name]))
            .await
    }

    /// Lets others import the user's library, or stops that.
    pub async fn set_library_published(
        &self,
        owner: String,
        name: String,
        published: bool,
    ) -> Result<Library> {
        let req = Request::new(Method::PATCH, &["libraries", &owner, &name]);
        self.fetch(req.json(&json!({ "published": published }))?)
            .await
    }

    /// One version with its source.
    pub async fn library_version(
        &self,
        owner: String,
        name: String,
        version: u32,
    ) -> Result<LibraryVersion> {
        let path = ["libraries", &owner, &name, &version.to_string()];
        self.fetch(Request::get(&path)).await
    }

    /// The sources of `owner/Name/version` paths (at most 32) and of everything
    /// they import, for the Pine engine.
    pub async fn resolve_libraries(&self, imports: Vec<String>) -> Result<ResolvedLibraries> {
        let req = Request::new(Method::POST, &["libraries", "resolve"]);
        self.fetch(req.json(&json!({ "imports": imports }))?).await
    }

    /// Publishes an indicator or strategy with its source to everyone on the
    /// server. `version` is that of the script: save it first.
    pub async fn publish_script(
        &self,
        script: String,
        version: i64,
        title: String,
        description: String,
    ) -> Result<CommunityScript> {
        let req = Request::new(Method::PUT, &["scripts", &script, "publication"]).if_match(version);
        let body = json!({ "title": title, "description": description });
        self.fetch(req.json(&body)?).await
    }

    /// The user's own publication of a script; `None` when it never had one.
    pub async fn script_publication(&self, script: String) -> Result<Option<CommunityScript>> {
        let path = ["scripts", &script, "publication"];
        match self.fetch(Request::get(&path)).await {
            Ok(publication) => Ok(Some(publication)),
            Err(Error::Api(err)) if err.status == 404 => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// Takes a script off the community list. Copies on charts keep working.
    pub async fn unpublish_script(&self, script: String) -> Result<CommunityScript> {
        let path = ["scripts", &script, "publication"];
        self.fetch(Request::new(Method::DELETE, &path)).await
    }

    /// Lists what users published.
    pub async fn community_scripts(&self, filter: CommunityFilter) -> Result<CommunityPage> {
        let req = Request::get(&["community", "scripts"])
            .query_opt("query", filter.query)
            .query_opt("ids", filter.ids.map(|ids| ids.join(",")))
            .query_opt("limit", filter.limit)
            .query_opt("offset", filter.offset);
        self.fetch(req).await
    }

    /// One community script with its source; `NotFound` once unpublished.
    pub async fn community_script(&self, script: String) -> Result<CommunityScript> {
        self.fetch(Request::get(&["community", "scripts", &script]))
            .await
    }
}
