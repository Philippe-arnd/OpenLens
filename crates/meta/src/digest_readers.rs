//! Who asked for the weekly digest by email (#1446, D-436): one project
//! setting per person, named by their id. It goes with the project, as its
//! other settings do, and with the person.

use super::*;

/// The start of the setting's name; the person's id follows.
const PREFIX: &str = "digest_email:";

/// Forget what the person `id` asked for, in every project, on the caller's
/// connection.
pub(crate) fn forget_in(c: &Connection, id: &str) -> Result<()> {
    c.execute(
        "DELETE FROM settings WHERE substr(key, 1, 8) = 'project:' \
         AND substr(key, -length(?1)) = ?1",
        [format!(":{PREFIX}{id}")],
    )?;
    Ok(())
}

impl Meta {
    /// The ids of the people who asked for the digest of `project`. Whether
    /// each may still read it is the caller's to check.
    pub fn digest_readers(&self, project: &str) -> Result<Vec<String>> {
        let all = self.project_settings(project, PREFIX)?;
        Ok(all.into_iter().map(|(id, _)| id).collect())
    }

    /// Whether the person `user` asked for the digest of `project`.
    pub fn reads_digest(&self, project: &str, user: &str) -> Result<bool> {
        let name = format!("{PREFIX}{user}");
        Ok(self.project_setting(project, &name)?.is_some())
    }

    /// Send the digest of `project` to the person `user`, or stop.
    pub fn set_digest_reader(&self, project: &str, user: &str, on: bool) -> Result<()> {
        let name = format!("{PREFIX}{user}");
        self.set_project_setting(project, &name, if on { "on" } else { "" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_goes_with_the_person_and_with_the_project() {
        let m = Meta::in_memory().unwrap();
        let shop = m.create_project("Shop", None).unwrap().id;
        let blog = m.create_project("Blog", None).unwrap().id;
        let person = |name: &str| {
            let email = format!("{name}\u{40}example.com");
            m.upsert_user(&email, "viewer", None).unwrap().id
        };
        let (ana, bo) = (person("ana"), person("bo"));
        for (project, who) in [(&shop, &ana), (&shop, &bo), (&blog, &ana)] {
            m.set_digest_reader(project, who, true).unwrap();
        }
        assert!(m.reads_digest(&shop, &ana).unwrap());
        assert_eq!(m.digest_readers(&shop).unwrap().len(), 2);
        // What is collected is erased, not who reads.
        m.erase_collected(&shop).unwrap();
        assert_eq!(m.digest_readers(&shop).unwrap().len(), 2);

        assert!(m.delete_user(&ana).unwrap());
        assert_eq!(m.digest_readers(&shop).unwrap(), std::slice::from_ref(&bo));
        assert!(m.digest_readers(&blog).unwrap().is_empty());

        assert!(m.delete_project(&shop).unwrap());
        assert!(m.digest_readers(&shop).unwrap().is_empty());
        m.set_digest_reader(&blog, &bo, true).unwrap();
        m.set_digest_reader(&blog, &bo, false).unwrap();
        assert!(!m.reads_digest(&blog, &bo).unwrap());
    }
}
