//! The one list of tools. It drives the sidebar and the command palette.

use eframe::egui::{Context, Ui};

use crate::files::OpenedFile;
use crate::tools::{
    base64::Base64Tool, convert::ConvertTool, diff::DiffTool, hash::HashTool, json::JsonTool,
    jwt::JwtTool, list::ListTool, text_stats::TextStatsTool, url::UrlTool,
};

pub trait Tool {
    fn ui(&mut self, ui: &mut Ui);
    /// Files dropped on the window, at least one.
    fn accept_files(&mut self, ctx: &Context, files: Vec<OpenedFile>);
}

pub struct ToolDef {
    pub title: &'static str,
    pub blurb: &'static str,
    /// Lowercase, for the palette.
    pub keywords: &'static [&'static str],
    pub create: fn() -> Box<dyn Tool>,
}

pub const TOOLS: &[ToolDef] = &[
    ToolDef {
        title: "JSON Formatter",
        blurb: "Pretty-print, minify, sort keys and validate",
        keywords: &["beautify", "pretty", "minify", "validate", "check", "lint"],
        create: || Box::new(JsonTool::default()),
    },
    ToolDef {
        title: "Diff Checker",
        blurb: "Compare two texts line by line",
        keywords: &["compare", "changes", "difference", "patch", "text"],
        create: || Box::new(DiffTool::default()),
    },
    ToolDef {
        title: "Base64",
        blurb: "Encode and decode text and files",
        keywords: &["b64", "base64url", "encode", "decode", "url safe", "binary"],
        create: || Box::new(Base64Tool::default()),
    },
    ToolDef {
        title: "JWT Decoder",
        blurb: "Read a token's header, payload and claims",
        keywords: &["token", "bearer", "jws", "jwe", "claims", "expiry", "auth", "oauth"],
        create: || Box::new(JwtTool::default()),
    },
    ToolDef {
        title: "URL Encoder",
        blurb: "Percent-encode and decode text, URLs and form data",
        keywords: &["percent", "escape", "uri", "urlencode", "decode", "query string", "form"],
        create: || Box::new(UrlTool::default()),
    },
    ToolDef {
        title: "Hash / HMAC",
        blurb: "Hash text and files, sign with a key and check a hash",
        keywords: &["md5", "sha1", "sha256", "sha384", "sha512", "checksum", "digest", "signature"],
        create: || Box::new(HashTool::default()),
    },
    ToolDef {
        title: "YAML / TOML / JSON",
        blurb: "Convert configuration files between formats",
        keywords: &["converter", "yml", "config", "transform", "yaml to json", "json to yaml"],
        create: || Box::new(ConvertTool::default()),
    },
    ToolDef {
        title: "List Tools",
        blurb: "Sort lines, remove duplicates and trim",
        keywords: &["sort", "dedupe", "unique", "duplicates", "trim", "lines", "crlf", "natural"],
        create: || Box::new(ListTool::default()),
    },
    ToolDef {
        title: "Text Stats",
        blurb: "Count characters, words, lines and reading time",
        keywords: &["word count", "characters", "length", "frequency", "reading time", "bytes"],
        create: || Box::new(TextStatsTool::default()),
    },
];
