//! A tool call that makes several changes, one request each. When one is
//! refused, the error names the changes already made: an agent that
//! corrects its call and sends it again would make them twice.

use serde_json::Value;

/// The changes a call has made so far.
#[derive(Default)]
pub(crate) struct Steps(Vec<String>);

impl Steps {
    /// The answer to the change `name`, noted as made when it is one.
    pub(crate) fn change(
        &mut self,
        name: &str,
        answer: Result<Value, String>,
    ) -> Result<Value, String> {
        let v = self.read(answer)?;
        self.0.push(match v["id"].as_i64() {
            Some(id) => format!("{name} (id {id})"),
            None => name.to_owned(),
        });
        Ok(v)
    }

    /// The answer to a request that changes nothing.
    pub(crate) fn read(&self, answer: Result<Value, String>) -> Result<Value, String> {
        answer.map_err(|e| {
            if self.0.is_empty() {
                e
            } else {
                format!(
                    "{e}. The call stopped there. Already done, do not send it again: {}",
                    self.0.join(", ")
                )
            }
        })
    }
}
