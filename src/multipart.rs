use crate::{request::Body, CallResult, Client, Error, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::multipart::{Form, Part};

/// Replayable multipart fields. The size limit covers the total payload of
/// text fields and file bytes, excluding the generated MIME framing.
pub struct Upload {
    fields: Vec<(String, String)>,
    files: Vec<(String, String, Vec<u8>)>,
    pairs: Vec<(String, String, Vec<u8>)>,
    // Base64 pairs after validation, so retries reuse one encoding.
    encoded: Vec<(String, String, String)>,
    limit: usize,
}
impl Default for Upload {
    fn default() -> Self {
        Self::new()
    }
}
impl Upload {
    /// Create a form with a 16 MiB payload limit.
    pub fn new() -> Self {
        Self {
            fields: Vec::new(),
            files: Vec::new(),
            pairs: Vec::new(),
            encoded: Vec::new(),
            limit: crate::UPLOAD_LIMIT,
        }
    }
    /// Limit the sum of text values and file bytes, including base64 expansion.
    pub fn limit(mut self, bytes: usize) -> Self {
        self.limit = bytes;
        self
    }
    /// Add a text field, preserving its bracket notation.
    pub fn field(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.fields.push((name.into(), value.into()));
        self
    }
    /// Add a binary file part for methods accepting an uploaded file.
    /// Use [Self::base64_file] for CRM document templates: `call_multipart`
    /// rejects binary parts for their add and update methods before HTTP.
    pub fn file(
        mut self,
        name: impl Into<String>,
        filename: impl Into<String>,
        data: Vec<u8>,
    ) -> Self {
        self.files.push((name.into(), filename.into(), data));
        self
    }
    /// Send binary input as two text fields: `name[0]` for the filename
    /// and `name[1]` for standard padded base64. For example, the REST v1
    /// CRM template methods read this pair under `fields[file]`.
    /// The payload limit includes the filename and encoded content.
    /// Do not reuse this key for another text value or file in the same form.
    pub fn base64_file(
        mut self,
        name: impl Into<String>,
        filename: impl Into<String>,
        data: Vec<u8>,
    ) -> Self {
        self.pairs.push((name.into(), filename.into(), data));
        self
    }

    // Only the typed method may supply the top-level template ID. Passing a
    // binary part here could also turn a file replacement into a metadata-only update.
    #[cfg(feature = "typed")]
    pub(crate) fn validate_template_fields(&self) -> Result<()> {
        let keys = self
            .fields
            .iter()
            .map(|(key, _)| key)
            .chain(self.pairs.iter().map(|(key, _, _)| key));
        if !self.files.is_empty() {
            return Err(Error::Params("use base64_file for CRM templates".into()));
        }
        for key in keys {
            if !key.starts_with("fields[") || !key.ends_with(']') || key.starts_with("fields[]") {
                return Err(Error::Params(
                    "expected only fields[...] in the template form".into(),
                ));
            }
        }
        Ok(())
    }

    // The template handlers read `fields.file` only as `[name, base64]` and
    // answer HTTP 400 to a binary part, so stop before an unusable write.
    // Other methods, such as `disk.*`, still accept binary parts.
    fn check_template_method(&self, method: &str) -> Result<()> {
        const TEMPLATE_WRITES: [&str; 2] = [
            "crm.documentgenerator.template.add",
            "crm.documentgenerator.template.update",
        ];
        if !self.files.is_empty()
            && TEMPLATE_WRITES
                .iter()
                .any(|m| m.eq_ignore_ascii_case(method))
        {
            return Err(Error::Params(
                "CRM templates do not accept binary file parts; use Upload::base64_file".into(),
            ));
        }
        Ok(())
    }

    fn validate(&self) -> Result<()> {
        let valid = |s: &str| !s.is_empty() && !s.chars().any(char::is_control);
        let mut left = self.limit;
        let mut check = |name: &str, len: usize| {
            if !valid(name) || name.eq_ignore_ascii_case("auth") {
                return Err(Error::Params("invalid or reserved form field".into()));
            }
            left = left
                .checked_sub(len)
                .ok_or_else(|| Error::Params("multipart payload exceeds size limit".into()))?;
            Ok(())
        };
        for (name, text) in &self.fields {
            check(name, text.len())?;
        }
        for (name, filename, data) in &self.files {
            if !valid(filename) {
                return Err(Error::Params("invalid filename".into()));
            }
            check(name, data.len())?;
        }
        // A PHP form key cannot be both an array pair and a scalar.
        // Reusing a pair would silently replace its earlier filename and bytes.
        let overlaps = |a: &str, b: &str| {
            let nested = |a: &str, b: &str| a.strip_prefix(b).is_some_and(|s| s.starts_with('['));
            a == b || nested(a, b) || nested(b, a)
        };
        for (i, (name, filename, data)) in self.pairs.iter().enumerate() {
            if self.fields.iter().any(|(k, _)| overlaps(k, name))
                || self
                    .files
                    .iter()
                    .chain(&self.pairs[..i])
                    .any(|(k, _, _)| overlaps(k, name))
            {
                return Err(Error::Params("conflicting base64 file fields".into()));
            }
            if !valid(filename) || data.is_empty() {
                return Err(Error::Params("invalid base64 file".into()));
            }
            let size = base64::encoded_len(data.len(), true)
                .and_then(|n| n.checked_add(filename.len()))
                .ok_or_else(|| Error::Params("encoded file too large".into()))?;
            check(name, size)?;
        }
        Ok(())
    }
    pub(crate) fn form(&self) -> Form {
        let mut form = Form::new();
        for (name, text) in &self.fields {
            form = form.text(name.clone(), text.clone());
        }
        for (name, filename, data) in &self.files {
            form = form.part(
                name.clone(),
                Part::bytes(data.clone()).file_name(filename.clone()),
            );
        }
        for (name, filename, data) in &self.pairs {
            form = form
                .text(format!("{name}[0]"), filename.clone())
                .text(format!("{name}[1]"), STANDARD.encode(data));
        }
        for (name, filename, text) in &self.encoded {
            form = form
                .text(format!("{name}[0]"), filename.clone())
                .text(format!("{name}[1]"), text.clone());
        }
        form
    }
    /// Same parts as [Self::form], moving buffers instead of copying them.
    pub(crate) fn into_form(self) -> Form {
        let mut form = Form::new();
        for (name, text) in self.fields {
            form = form.text(name, text);
        }
        for (name, filename, data) in self.files {
            form = form.part(name, Part::bytes(data).file_name(filename));
        }
        for (name, filename, data) in self.pairs {
            form = form
                .text(format!("{name}[0]"), filename)
                .text(format!("{name}[1]"), STANDARD.encode(data));
        }
        for (name, filename, text) in self.encoded {
            form = form
                .text(format!("{name}[0]"), filename)
                .text(format!("{name}[1]"), text);
        }
        form
    }
    // Encode each base64 pair once, releasing its raw bytes as it goes.
    // The form keeps the same part order: these parts still come last.
    fn encode_pairs(mut self) -> Self {
        let pairs = std::mem::take(&mut self.pairs);
        self.encoded.extend(
            pairs
                .into_iter()
                .map(|(name, filename, data)| (name, filename, STANDARD.encode(data))),
        );
        self
    }
}
impl Client {
    /// Send a buffered REST v1 upload. Ambiguous failures are not retried.
    pub async fn call_multipart(&self, method: &str, upload: Upload) -> Result<CallResult> {
        if self.is_v3() {
            return Err(Error::V3Unsupported("call_multipart"));
        }
        upload.validate()?;
        upload.check_template_method(method)?;
        self.execute(method, Body::Form(upload.encode_pairs()), false)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::{matchers::method, Mock, MockServer, ResponseTemplate};

    fn upload() -> Upload {
        Upload::new()
            .field("fields[active]", "N")
            .file("file", "a.bin", vec![0, 1, 2, 127])
            .base64_file("fields[file]", "a.docx", vec![251, 255, 0, 1])
            .base64_file("fields[other]", "b.docx", (0..=255).collect())
    }

    // Each form's body with its random boundary replaced by a fixed one.
    async fn bodies(forms: Vec<Form>) -> Vec<String> {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let client = reqwest::Client::new();
        for form in forms {
            client
                .post(server.uri())
                .multipart(form)
                .send()
                .await
                .unwrap();
        }
        let mut out = Vec::new();
        for request in server.received_requests().await.unwrap() {
            let kind = request.headers["content-type"].to_str().unwrap();
            let boundary = kind.split("boundary=").nth(1).unwrap();
            let body = String::from_utf8(request.body).unwrap();
            out.push(body.replace(boundary, "BOUNDARY"));
        }
        out
    }

    #[tokio::test]
    async fn encoded_pairs_send_the_same_form() {
        let raw = upload().form();
        let encoded = upload().encode_pairs();
        let replay = encoded.form();
        let last = encoded.into_form();
        let bodies = bodies(vec![raw, replay, last]).await;
        assert_eq!(bodies.len(), 3);
        assert!(bodies[0].contains("+/8AAQ=="));
        assert_eq!(bodies[0], bodies[1]);
        assert_eq!(bodies[0], bodies[2]);
    }
}
