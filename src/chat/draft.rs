use super::*;

#[derive(Clone)]
pub struct Draft {
    pub text: TextEdit,
    pub files: Vec<Attachment>,
    pub quotes: Vec<String>,
}
impl Default for Draft {
    fn default() -> Self {
        Self {
            text: TextEdit::new(""),
            files: vec![],
            quotes: vec![],
        }
    }
}
impl Draft {
    pub fn empty(&self) -> bool {
        self.text.text.trim().is_empty() && self.files.is_empty() && self.quotes.is_empty()
    }
    pub fn summary(&self) -> String {
        if self.text.text.trim().is_empty() {
            if let Some(quote) = self.quotes.first() {
                return format!("引用 · {}", quote.chars().take(150).collect::<String>());
            }
            self.files
                .iter()
                .map(Attachment::name)
                .collect::<Vec<_>>()
                .join("、")
        } else {
            self.text.text.trim().chars().take(160).collect()
        }
    }
    pub fn display_text(&self) -> String {
        let (mut text, _, _) = crate::references::input(&self.text, &self.quotes);
        for f in &self.files {
            if let Attachment::File(path) = f {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push('@');
                text.push_str(&path.display().to_string());
            }
        }
        text
    }
    pub fn user_parts(&self) -> Vec<crate::items::UserPart> {
        use crate::items::UserPart;
        use crate::references::{Inline, WebReference};
        let inline = self
            .text
            .pills()
            .filter_map(|(_, id)| match Inline::decode(id)? {
                Inline::Image(url) => crate::items::image_part(url),
                Inline::Web(body) => {
                    crate::items::image_part(WebReference::decode(body)?.screenshot()?)
                }
                Inline::Audio(url) => Some(UserPart::Audio(url.to_owned())),
                _ => None,
            });
        let files = self
            .files
            .iter()
            .flat_map(Attachment::outgoing)
            .map(|f| match f {
                Attachment::Image(p) => UserPart::Image(p),
                Attachment::Clipboard { bytes, .. } => UserPart::ImageData(bytes),
                Attachment::Annotated(image) => UserPart::ImageData(image.output.clone()),
                Attachment::Audio(p) => UserPart::Audio(p.to_string_lossy().into_owned()),
                Attachment::File(p) => UserPart::File(p.to_string_lossy().into_owned()),
            });
        inline.chain(files).collect()
    }
    pub(super) fn input(&self, model: &Value) -> Vec<Value> {
        let (mut text, elements, mut input) = crate::references::input(&self.text, &self.quotes);
        for f in self.files.iter().flat_map(Attachment::outgoing) {
            let part = f.input(model);
            // Codex consumes mentions as metadata. Include file references in the prompt too.
            if part["type"] == "mention" {
                text.push_str(&format!("\n@{}", part["path"].as_str().unwrap()));
            }
            input.push(part);
        }
        if !text.is_empty() {
            let mut body = json!({"type":"text","text":text});
            if !elements.is_empty() {
                body["text_elements"] = Value::Array(elements);
            }
            input.insert(0, body);
        }
        input
    }
}
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Options {
    pub plan: bool,
    pub controls: crate::controls::Overrides,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub speed: Option<String>,
}

impl Options {
    pub(crate) fn thread_config(
        &self,
        resolved_model: Option<&str>,
        config: &Config,
        prefs: &crate::preferences::Preferences,
    ) -> Value {
        let mut overrides = self.controls.config();
        crate::audio_tool::configure(&mut overrides, self, resolved_model, config, prefs);
        overrides
    }
}
