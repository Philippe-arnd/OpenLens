//! Form errors tied to their fields (#683).
//!
//! A form that fails comes back with:
//! - an error summary above the form, focused on load (`autofocus` on a
//!   `tabindex="-1"` box, no script), listing each error as a link to its
//!   field;
//! - each field's own message next to it, the field marked
//!   `aria-invalid="true"` and pointing at its message with
//!   `aria-describedby`, so a screen reader reads the error with the field;
//! - the values the person typed, so nothing has to be typed again
//!   (never a password: the caller keeps only what is safe to show).
//!
//! Errors are keyed by the field's element `id`. An error with no field
//! (the server failed, too many tries) is listed in the summary as text.

use maud::{Markup, html};

/// The errors of a form just posted, and the values it kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormErrors {
    /// (field id, message); an empty id is an error of the whole form.
    errors: Vec<(String, String)>,
    /// (field id, value typed).
    values: Vec<(String, String)>,
}

/// A message as shown: trimmed, first letter upper case (engine messages
/// start lower case, to read well inside a CLI or API error).
fn sentence(msg: &str) -> String {
    let msg = msg.trim();
    let mut chars = msg.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

impl FormErrors {
    /// No error: the form as first shown.
    pub fn new() -> Self {
        Self::default()
    }

    /// One error of the whole form, tied to no field.
    pub fn form(msg: &str) -> Self {
        Self::new().with_form(msg)
    }

    /// One error tied to the field with this element id.
    pub fn field(id: &str, msg: &str) -> Self {
        Self::new().with_field(id, msg)
    }

    /// Add an error tied to the field with this element id.
    #[must_use]
    pub fn with_field(mut self, id: &str, msg: &str) -> Self {
        self.errors.push((id.to_owned(), sentence(msg)));
        self
    }

    /// Add an error of the whole form.
    #[must_use]
    pub fn with_form(self, msg: &str) -> Self {
        self.with_field("", msg)
    }

    /// Keep the value typed in this field, to show it again.
    #[must_use]
    pub fn keep(mut self, id: &str, value: &str) -> Self {
        self.values.push((id.to_owned(), value.to_owned()));
        self
    }

    /// No error at all.
    pub fn is_empty(&self) -> bool {
        self.errors.is_empty()
    }

    /// The first error of this field.
    pub fn error(&self, id: &str) -> Option<&str> {
        if id.is_empty() {
            return None;
        }
        self.errors
            .iter()
            .find(|(f, _)| f == id)
            .map(|(_, m)| m.as_str())
    }

    /// `aria-invalid="true"` for a field with an error, else no attribute:
    /// `aria-invalid=[errors.invalid("id")]`.
    pub fn invalid(&self, id: &str) -> Option<&'static str> {
        self.error(id).map(|_| "true")
    }

    /// The id of the field's message, for `aria-describedby`, while it has
    /// an error.
    pub fn described_by(&self, id: &str) -> Option<String> {
        self.error(id).map(|_| format!("{id}-error"))
    }

    /// The value typed in this field when the form failed, else `stored`
    /// (the value saved before).
    pub fn value<'a>(&'a self, id: &str, stored: Option<&'a str>) -> Option<&'a str> {
        if self.is_empty() {
            return stored;
        }
        self.values
            .iter()
            .find(|(f, _)| f == id)
            .map(|(_, v)| v.as_str())
            .or(stored)
    }

    /// The field's own message, placed inside its `label.field`. It is
    /// hidden from the accessibility tree there, so it is not read twice
    /// as part of the label; `aria-describedby` still reads it with the
    /// field (a description may point at a hidden element).
    pub fn message(&self, id: &str) -> Markup {
        html! {
            @if let Some(m) = self.error(id) {
                span.field-error id={ (id) "-error" } aria-hidden="true" { (m) }
            }
        }
    }

    /// The error summary, above the form: focused when the page loads,
    /// each error a link to its field. Nothing when there is no error.
    /// One per page (its heading id is fixed).
    pub fn summary(&self) -> Markup {
        let n = self.errors.len();
        html! {
            @if n > 0 {
                div.alert.error-summary role="group" tabindex="-1" autofocus aria-labelledby="error-summary-h" {
                    h2 #error-summary-h {
                        @if n == 1 { "Not done: one thing to fix" } @else { "Not done: " (n) " things to fix" }
                    }
                    ul {
                        @for (id, m) in &self.errors {
                            li {
                                @if id.is_empty() { (m) } @else { a href={ "#" (id) } { (m) } }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// The opening tag of the element with this `id`.
    fn tag_of<'a>(html: &'a str, id: &str) -> &'a str {
        let at = html.find(&format!("id=\"{id}\"")).unwrap();
        let start = html[..at].rfind('<').unwrap();
        let end = at + html[at..].find('>').unwrap();
        &html[start..=end]
    }

    #[test]
    fn summary_links_each_field_error_and_lists_form_errors_as_text() {
        let e = FormErrors::field("email", "invalid email").with_form("try again");
        let html = e.summary().into_string();
        let summary = tag_of(&html, "error-summary-h");
        assert!(summary.starts_with("<h2"));
        assert!(html.contains("autofocus"), "focused on a failed submit");
        assert!(html.contains(r##"<a href="#email">Invalid email</a>"##));
        assert!(
            html.contains("<li>Try again</li>"),
            "no link without a field"
        );
        assert!(FormErrors::new().summary().into_string().is_empty());
    }

    #[test]
    fn a_field_with_an_error_points_at_its_message() {
        let e = FormErrors::field("email", "invalid email");
        assert_eq!(e.invalid("email"), Some("true"));
        assert_eq!(e.invalid("name"), None);
        let id = e.described_by("email").unwrap();
        let msg = e.message("email").into_string();
        assert!(msg.contains(&format!("id=\"{id}\"")));
        assert!(e.message("name").into_string().is_empty());
        // A form-level error marks no field.
        assert_eq!(FormErrors::form("oops").invalid(""), None);
    }

    #[test]
    fn typed_values_come_back_only_after_a_failure() {
        let failed = FormErrors::field("tz", "bad").keep("name", "Ada");
        assert_eq!(failed.value("name", Some("old")), Some("Ada"));
        assert_eq!(failed.value("tz", Some("old")), Some("old"));
        let fresh = FormErrors::new().keep("name", "Ada");
        assert_eq!(fresh.value("name", Some("old")), Some("old"));
    }
}
