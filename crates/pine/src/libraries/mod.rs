//! Pine libraries: `import <owner>/<Library>/<version> [as alias]`.
//!
//! The crate does no I/O: the host hands library sources to the compiler
//! through a [`LibraryResolver`] (the web app from its server cache, the
//! server from its database). [`imports`] lists what a script imports, so a
//! host can fetch sources before compiling; [`compile_with`](crate::compile_with)
//! loads every library transitively, detects cycles and checks the importing
//! script against the libraries' exports.
//!
//! Library code is parsed with its spans moved past the importing script's
//! source (each library gets its own byte range), so the checker and the
//! runtime can tell library positions from script positions. Diagnostics and
//! runtime errors inside a library point at the `import` statement of the
//! script that (directly or through other libraries) imported it.

use std::collections::HashMap;
use std::fmt;

use crate::ast::{self, StmtKind};
use crate::span::{Diagnostic, LineIndex, Span};

/// Most libraries one script may load, its transitive imports included.
pub const MAX_LIBRARIES: usize = 64;

/// A library version: `owner/Name/version`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LibraryPath {
    /// The publishing user's name.
    pub owner: String,
    /// The library's title (its `library()` title).
    pub name: String,
    /// The version, starting at 1.
    pub version: u32,
}

impl LibraryPath {
    /// Builds a path.
    pub fn new(owner: impl Into<String>, name: impl Into<String>, version: u32) -> Self {
        Self {
            owner: owner.into(),
            name: name.into(),
            version,
        }
    }

    /// Parses `owner/Name/version` (whitespace around the parts is ignored).
    pub fn parse(s: &str) -> Option<Self> {
        let mut it = s.split('/').map(str::trim);
        let (owner, name, version) = (it.next()?, it.next()?, it.next()?);
        if it.next().is_some() || owner.is_empty() || name.is_empty() {
            return None;
        }
        Some(Self::new(owner, name, version.parse().ok()?))
    }
}

impl fmt::Display for LibraryPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}/{}", self.owner, self.name, self.version)
    }
}

/// Supplies library sources to the compiler.
pub trait LibraryResolver {
    /// The source of `path`, or a short reason why it cannot be imported
    /// (e.g. "not found", "not published"); the reason ends up in a
    /// diagnostic on the `import` statement.
    fn source(&self, path: &LibraryPath) -> Result<String, String>;
}

/// A resolver without libraries: every import fails.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoLibraries;

impl LibraryResolver for NoLibraries {
    fn source(&self, _: &LibraryPath) -> Result<String, String> {
        Err("libraries are not available here".to_owned())
    }
}

impl<S: std::hash::BuildHasher> LibraryResolver for HashMap<LibraryPath, String, S> {
    fn source(&self, path: &LibraryPath) -> Result<String, String> {
        self.get(path)
            .cloned()
            .ok_or_else(|| "library not found".to_owned())
    }
}

impl<F: Fn(&LibraryPath) -> Result<String, String>> LibraryResolver for F {
    fn source(&self, path: &LibraryPath) -> Result<String, String> {
        self(path)
    }
}

/// One `import` statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportRef {
    /// The imported library version.
    pub path: LibraryPath,
    /// The namespace: the `as` alias, else the library name.
    pub alias: String,
    /// The whole statement.
    pub span: Span,
}

/// The `import` statements of a script, in source order. Works on scripts
/// that do not compile; statements that do not parse are left out. v4/v5
/// scripts are read as they are (imports do not change in the upgrade).
pub fn imports(src: &str) -> Vec<ImportRef> {
    script_imports(&crate::parse(src).script)
}

/// Whether `t` is a valid `library()` title (and library name in an
/// `import` path): ASCII letters, digits and `_`, not starting with a digit.
pub fn valid_title(t: &str) -> bool {
    !t.is_empty()
        && !t.starts_with(|c: char| c.is_ascii_digit())
        && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The `title` of a script's `library()` declaration, if it is a library
/// whose title is a string literal (positional or `title =`). Works on
/// scripts that do not compile.
///
/// ```
/// assert_eq!(candela_pine::libraries::library_title("//@version=6\nlibrary(\"Geo\")\n").as_deref(), Some("Geo"));
/// ```
pub fn library_title(src: &str) -> Option<String> {
    let parsed = crate::parse(src);
    parsed.script.stmts.iter().find_map(|s| {
        let StmtKind::Expr(e) = &s.kind else {
            return None;
        };
        let ast::ExprKind::Call { callee, args, .. } = &e.kind else {
            return None;
        };
        if !matches!(&callee.kind, ast::ExprKind::Ident(n) if n == "library") {
            return None;
        }
        let arg = args
            .iter()
            .find(|a| a.name.as_ref().is_some_and(|n| n.name == "title"))
            .or_else(|| args.first().filter(|a| a.name.is_none()))?;
        match &arg.value.kind {
            ast::ExprKind::Str(t) => Some(t.clone()),
            _ => None,
        }
    })
}

pub(crate) fn script_imports(script: &ast::Script) -> Vec<ImportRef> {
    script
        .stmts
        .iter()
        .filter_map(|s| match &s.kind {
            StmtKind::Import(i) => Some(ImportRef {
                path: LibraryPath::new(&i.owner, &i.library, i.version),
                alias: i
                    .alias
                    .as_ref()
                    .map_or_else(|| i.library.clone(), |a| a.name.clone()),
                span: s.span,
            }),
            _ => None,
        })
        .collect()
}

/// A loaded library: its v6 source and AST, with spans starting at `base`.
#[derive(Debug)]
pub(crate) struct Loaded {
    pub path: LibraryPath,
    /// The (upgraded) source; AST spans are `base + offset` into it.
    pub src: String,
    pub base: u32,
    pub script: ast::Script,
    /// `(alias, index into the loaded list, statement span)`.
    pub imports: Vec<(String, usize, Span)>,
    /// The `import` in the compiled script that led here.
    pub root_span: Span,
}

impl Loaded {
    /// Whether `span` lies in this library's source.
    pub fn contains(&self, span: Span) -> bool {
        span.start >= self.base && span.start <= self.base + self.src.len() as u32
    }

    /// `In library 'a/B/1', line 3:5: message`.
    pub fn located(&self, span: Span, message: &str) -> String {
        let local = span.start.saturating_sub(self.base);
        let lc = LineIndex::new(&self.src).line_col(&self.src, local);
        format!(
            "In library '{}', line {}:{}: {message}",
            self.path, lc.line, lc.col
        )
    }
}

/// The libraries of a script, dependencies before the libraries that
/// import them.
#[derive(Debug, Default)]
pub(crate) struct LoadedSet {
    pub libs: Vec<Loaded>,
    /// The compiled script's own imports: `(alias, library index, span)`.
    pub main: Vec<(String, usize, Span)>,
}

impl LoadedSet {
    /// One string holding the script and every library at its `base`
    /// (newlines in between), for checker messages that quote source text.
    pub fn virtual_source(&self, main: &str) -> String {
        let mut out = main.to_owned();
        for l in &self.libs {
            let pad = (l.base as usize).saturating_sub(out.len());
            out.extend(std::iter::repeat_n('\n', pad));
            out.push_str(&l.src);
        }
        out
    }
}

struct Loader<'r> {
    resolver: &'r dyn LibraryResolver,
    set: LoadedSet,
    index: HashMap<LibraryPath, Option<usize>>,
    next_base: u32,
    diags: Vec<Diagnostic>,
}

/// Loads every library `script` imports, transitively. Errors are reported
/// on the `import` statements of `script`.
pub(crate) fn load(
    script: &ast::Script,
    src_len: usize,
    resolver: &dyn LibraryResolver,
) -> Result<LoadedSet, Vec<Diagnostic>> {
    let mut l = Loader {
        resolver,
        set: LoadedSet::default(),
        index: HashMap::new(),
        next_base: u32::try_from(src_len).unwrap_or(u32::MAX).saturating_add(1),
        diags: Vec::new(),
    };
    let mut main = Vec::new();
    let mut stack = Vec::new();
    for imp in script_imports(script) {
        if let Some(i) = l.visit(&imp.path, imp.span, &mut stack) {
            main.push((imp.alias, i, imp.span));
        }
    }
    l.set.main = main;
    if l.diags.is_empty() {
        Ok(l.set)
    } else {
        l.diags.sort_by_key(|d| (d.span.start, d.span.end));
        l.diags.dedup();
        Err(l.diags)
    }
}

impl Loader<'_> {
    fn err(&mut self, span: Span, message: String) {
        self.diags.push(Diagnostic { span, message });
    }

    fn visit(
        &mut self,
        path: &LibraryPath,
        root: Span,
        stack: &mut Vec<LibraryPath>,
    ) -> Option<usize> {
        if stack.contains(path) {
            let mut chain: Vec<String> = stack.iter().map(ToString::to_string).collect();
            chain.push(path.to_string());
            self.err(root, format!("Circular import: {}", chain.join(" -> ")));
            return None;
        }
        if let Some(done) = self.index.get(path) {
            return *done;
        }
        // Failed libraries are remembered too, so an error is reported once.
        self.index.insert(path.clone(), None);
        if self.set.libs.len() >= MAX_LIBRARIES {
            self.err(
                root,
                format!("Too many libraries: a script can import at most {MAX_LIBRARIES}, including the libraries they import"),
            );
            return None;
        }
        let raw = match self.resolver.source(path) {
            Ok(s) => s,
            Err(e) => {
                let msg = match stack.last() {
                    Some(parent) => format!("Cannot import '{path}' (imported by '{parent}'): {e}"),
                    None => format!("Cannot import '{path}': {e}"),
                };
                self.err(root, msg);
                return None;
            }
        };
        let src = match crate::upgrade::declared_version(&raw) {
            Some((4 | 5, _)) => match crate::upgrade::upgrade_with(&raw, self.resolver) {
                Ok(up) => up.source,
                Err(ds) => {
                    self.lib_errors(path, &raw, 0, root, &ds);
                    return None;
                }
            },
            _ => raw,
        };
        let Ok(len) = u32::try_from(src.len()) else {
            self.err(root, format!("The library '{path}' is too large"));
            return None;
        };
        let base = self.next_base;
        let Some(end) = base.checked_add(len).and_then(|e| e.checked_add(1)) else {
            self.err(root, "The imported libraries are too large".to_owned());
            return None;
        };
        self.next_base = end;
        // Spans start at `base`: parse behind `base` newlines (blank lines
        // produce no tokens), so every position is unique across sources.
        let mut padded = String::with_capacity(base as usize + src.len());
        padded.extend(std::iter::repeat_n('\n', base as usize));
        padded.push_str(&src);
        let parsed = crate::parse(&padded);
        drop(padded);
        if !parsed.diagnostics.is_empty() {
            self.lib_errors(path, &src, base, root, &parsed.diagnostics);
            return None;
        }
        if parsed.script.kind() != Some(ast::ScriptKind::Library) {
            self.err(
                root,
                format!("'{path}' is not a library: it has no 'library()' declaration"),
            );
            return None;
        }
        stack.push(path.clone());
        let mut imports = Vec::new();
        for imp in script_imports(&parsed.script) {
            if let Some(i) = self.visit(&imp.path, root, stack) {
                imports.push((imp.alias, i, imp.span));
            }
        }
        stack.pop();
        let idx = self.set.libs.len();
        self.set.libs.push(Loaded {
            path: path.clone(),
            src,
            base,
            script: parsed.script,
            imports,
            root_span: root,
        });
        self.index.insert(path.clone(), Some(idx));
        Some(idx)
    }

    fn lib_errors(
        &mut self,
        path: &LibraryPath,
        src: &str,
        base: u32,
        root: Span,
        ds: &[Diagnostic],
    ) {
        let lib = Loaded {
            path: path.clone(),
            src: src.to_owned(),
            base,
            script: ast::Script::default(),
            imports: Vec::new(),
            root_span: root,
        };
        for d in ds.iter().take(5) {
            let msg = lib.located(d.span, &d.message);
            self.err(root, msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_parse_and_print() {
        let p = LibraryPath::parse(" alice / Geo / 3 ").unwrap();
        assert_eq!(p, LibraryPath::new("alice", "Geo", 3));
        assert_eq!(p.to_string(), "alice/Geo/3");
        assert!(LibraryPath::parse("alice/Geo").is_none());
        assert!(LibraryPath::parse("alice/Geo/x").is_none());
        assert!(LibraryPath::parse("/Geo/1").is_none());
        assert!(LibraryPath::parse("a/b/1/2").is_none());
    }

    #[test]
    fn imports_lists_aliases() {
        let src = "//@version=6\nindicator(\"x\")\nimport alice/Geo/3 as g\nimport bob/Util/1\nplot(close)\n";
        let im = imports(src);
        assert_eq!(im.len(), 2);
        assert_eq!(im[0].alias, "g");
        assert_eq!(im[1].alias, "Util");
        assert_eq!(im[1].path, LibraryPath::new("bob", "Util", 1));
    }
}
