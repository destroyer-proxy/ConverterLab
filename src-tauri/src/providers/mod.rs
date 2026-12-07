mod archives;
mod data;
mod documents;
mod images;
mod media;

pub(crate) use archives::ArchiveEntry;
use serde::Serialize;
use serde_json::{Map, Value};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Serialize)]
pub(crate) struct Capability {
    pub category: &'static str,
    pub inputs: Vec<&'static str>,
    pub output: &'static str,
    pub settings: Vec<Setting>,
    pub note: &'static str,
}

impl Capability {
    pub(crate) fn new(
        category: &'static str,
        inputs: &[&'static str],
        output: &'static str,
        settings: Vec<Setting>,
        note: &'static str,
    ) -> Self {
        Self {
            category,
            inputs: inputs.to_vec(),
            output,
            settings,
            note,
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Setting {
    key: &'static str,
    label: &'static str,
    kind: &'static str,
    min: Option<i32>,
    max: Option<i32>,
    choices: Vec<String>,
    default_value: Option<Value>,
}

impl Setting {
    pub(crate) fn number(
        key: &'static str,
        label: &'static str,
        min: i32,
        max: i32,
        default: Option<i32>,
    ) -> Self {
        Self {
            key,
            label,
            kind: "number",
            min: Some(min),
            max: Some(max),
            choices: Vec::new(),
            default_value: default.map(Value::from),
        }
    }

    pub(crate) fn toggle(key: &'static str, label: &'static str, default: bool) -> Self {
        Self {
            key,
            label,
            kind: "toggle",
            min: None,
            max: None,
            choices: Vec::new(),
            default_value: Some(Value::from(default)),
        }
    }

    pub(crate) fn select(
        key: &'static str,
        label: &'static str,
        choices: &[&str],
        default: &str,
    ) -> Self {
        Self {
            key,
            label,
            kind: "select",
            min: None,
            max: None,
            choices: choices.iter().map(|choice| (*choice).to_owned()).collect(),
            default_value: Some(Value::from(default)),
        }
    }

    pub(crate) fn contains(&self, key: &str) -> bool {
        self.key == key
    }

    pub(crate) fn validate(&self, value: &Value) -> Result<(), String> {
        let valid = match self.kind {
            "number" => value.as_i64().is_some_and(|number| {
                number >= i64::from(self.min.unwrap_or(i32::MIN))
                    && number <= i64::from(self.max.unwrap_or(i32::MAX))
            }),
            "toggle" => value.is_boolean(),
            "select" => value
                .as_str()
                .is_some_and(|choice| self.choices.iter().any(|item| item == choice)),
            _ => false,
        };
        if valid {
            Ok(())
        } else {
            Err(format!("Invalid value for {}.", self.label))
        }
    }
}

pub(crate) struct Context<'a> {
    pub source: &'a Path,
    pub destination: &'a Path,
    pub input: &'a str,
    pub output: &'a str,
    pub options: &'a Map<String, Value>,
    pub cancelled: &'a AtomicBool,
    pub(crate) report: &'a dyn Fn(f64),
}

impl Context<'_> {
    pub(crate) fn check_cancelled(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::Acquire) {
            Err("Conversion cancelled.".into())
        } else {
            Ok(())
        }
    }

    pub(crate) fn number(&self, key: &str) -> Option<u32> {
        self.options.get(key)?.as_u64()?.try_into().ok()
    }

    pub(crate) fn flag(&self, key: &str) -> bool {
        self.options
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    pub(crate) fn choice(&self, key: &str) -> Option<&str> {
        self.options.get(key)?.as_str()
    }

    pub(crate) fn progress(&self, fraction: f64) {
        if fraction.is_finite() {
            (self.report)(fraction.clamp(0.0, 0.99));
        }
    }
}

pub(crate) struct Registry {
    media: media::Media,
    pub capabilities: Vec<Capability>,
}

impl Registry {
    pub(crate) fn discover(resource_dir: Option<&Path>) -> Self {
        let media = media::Media::discover(resource_dir);
        let capabilities = [
            images::capabilities(),
            media.capabilities(),
            documents::capabilities(),
            archives::capabilities(),
            data::capabilities(),
        ]
        .into_iter()
        .flatten()
        .collect();
        Self {
            media,
            capabilities,
        }
    }

    pub(crate) fn media_available(&self) -> bool {
        self.media.available()
    }

    pub(crate) fn detect(&self, path: &Path) -> (Option<&'static str>, Option<bool>) {
        if let Some(format) = Self::detect_local(path) {
            return (Some(format), None);
        }
        self.media
            .detect_with_audio(path)
            .map_or((None, None), |(format, has_audio)| {
                (Some(format), Some(has_audio))
            })
    }

    fn detect_local(path: &Path) -> Option<&'static str> {
        if path.is_dir() {
            return Some("folder");
        }
        if !path.is_file() {
            return None;
        }
        if let Some(format) = images::detect(path) {
            return Some(format);
        }
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        let extension = Path::new(&name)
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default();
        for (suffix, format) in [
            (".tar.gz", "tar.gz"),
            (".tar.bz2", "tar.bz2"),
            (".tar.xz", "tar.xz"),
        ] {
            if name.ends_with(suffix) {
                return Some(format);
            }
        }
        match extension {
            "txt" => Some("txt"),
            "md" | "markdown" => Some("md"),
            "html" | "htm" => Some("html"),
            "pdf" => Some("pdf"),
            "docx" => Some("docx"),
            "odt" => Some("odt"),
            "rtf" => Some("rtf"),
            "epub" => Some("epub"),
            "svg" => Some("svg"),
            "zip" => Some("zip"),
            "tar" => Some("tar"),
            "gz" => Some("gz"),
            "bz2" => Some("bz2"),
            "xz" => Some("xz"),
            "7z" => Some("7z"),
            "json" => Some("json"),
            "csv" => Some("csv"),
            "xml" => Some("xml"),
            "yaml" | "yml" => Some("yaml"),
            "toml" => Some("toml"),
            _ => None,
        }
    }

    pub(crate) fn capability_for(
        &self,
        input: &str,
        output: &str,
        category: Option<&str>,
    ) -> Option<&Capability> {
        self.capabilities.iter().find(|item| {
            item.output == output
                && item.inputs.contains(&input)
                && category.is_none_or(|category| item.category == category)
        })
    }

    pub(crate) fn convert(&self, category: &str, context: &Context<'_>) -> Result<(), String> {
        match category {
            "images" => images::convert(context),
            "archives" => archives::convert(context),
            "documents" => documents::convert(context),
            "data" => data::convert(context),
            "video" | "audio" => self.media.convert(context),
            _ => Err("This provider is unavailable.".into()),
        }
    }

    pub(crate) fn archive_many(
        &self,
        context: &Context<'_>,
        paths: &[std::path::PathBuf],
    ) -> Result<(), String> {
        archives::convert_many(context, paths)
    }

    pub(crate) fn inspect_archive(
        &self,
        path: &Path,
        format: &str,
    ) -> Result<Vec<ArchiveEntry>, String> {
        archives::inspect(path, format)
    }
}
