//! The lifecycle rules of a bucket that would put the events out of reach
//! (D-348).

/// The storage classes whose objects have to be asked for hours before they
/// can be read. The others (Standard-IA, One Zone-IA, Glacier Instant
/// Retrieval, Intelligent-Tiering) answer at once.
const ARCHIVES: [&str; 2] = ["GLACIER", "DEEP_ARCHIVE"];

/// The texts between `<tag>` and `</tag>` in `xml`.
fn all<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let parts: Vec<&str> = xml.split(open.as_str()).skip(1).collect();
    parts
        .into_iter()
        .filter_map(|part| part.split(close.as_str()).next())
        .map(str::trim)
        .collect()
}

/// Whether `rule` can reach the keys that start with `events`: not when it
/// is for another folder. A rule with any other filter can.
fn reaches(rule: &str, events: &str) -> bool {
    let prefixes = all(rule, "Prefix");
    prefixes.is_empty()
        || prefixes.iter().any(|prefix| {
            // An escaped character: not worth reading, so it counts.
            prefix.contains('&') || events.starts_with(prefix) || prefix.starts_with(events)
        })
}

/// Read `GetBucketLifecycleConfiguration`: the fewest days after which an
/// enabled rule archives the objects whose key starts with `events`. A move at
/// a fixed date counts as 0 days, as does one that does not say when.
pub(crate) fn parse_min_archive(xml: &str, events: &str) -> Option<u32> {
    all(xml, "Rule")
        .into_iter()
        .filter(|rule| rule.contains("<Status>Enabled</Status>") && reaches(rule, events))
        .flat_map(|rule| all(rule, "Transition"))
        .filter(|to| all(to, "StorageClass").iter().any(|c| ARCHIVES.contains(c)))
        .map(|to| {
            let days = all(to, "Days").first().and_then(|d| d.parse().ok());
            days.unwrap_or(0)
        })
        .min()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(rules: &str) -> Option<u32> {
        let xml = format!("<LifecycleConfiguration>{rules}</LifecycleConfiguration>");
        parse_min_archive(&xml, "prod/events/")
    }

    fn rule(filter: &str, when: &str, class: &str) -> String {
        format!(
            "<Rule><ID>x</ID>{filter}<Status>Enabled</Status><Transition>{when}<StorageClass>{class}</StorageClass></Transition></Rule>"
        )
    }

    #[test]
    fn only_the_classes_that_do_not_answer_at_once_count() {
        let after = |class: &str| read(&rule("", "<Days>90</Days>", class));
        assert_eq!(after("GLACIER"), Some(90));
        assert_eq!(after("DEEP_ARCHIVE"), Some(90));
        for class in [
            "GLACIER_IR",
            "STANDARD_IA",
            "ONEZONE_IA",
            "INTELLIGENT_TIERING",
        ] {
            assert_eq!(after(class), None, "{class}");
        }
        assert_eq!(read(""), None);
        let fixed = "<Date>2027-01-01T00:00:00Z</Date>";
        assert_eq!(read(&rule("", fixed, "GLACIER")), Some(0));
    }

    #[test]
    fn the_first_move_of_an_enabled_rule_counts() {
        let two = "<Rule><Status>Enabled</Status>\
            <Transition><Days>30</Days><StorageClass>STANDARD_IA</StorageClass></Transition>\
            <Transition><Days>180</Days><StorageClass>GLACIER</StorageClass></Transition></Rule>";
        let sooner = rule("", "<Days>60</Days>", "DEEP_ARCHIVE");
        assert_eq!(read(two), Some(180));
        assert_eq!(read(&format!("{two}{sooner}")), Some(60));
        let off = sooner.replace("Enabled", "Disabled");
        assert_eq!(read(&format!("{two}{off}")), Some(180));
        let old_versions = "<Rule><Status>Enabled</Status><NoncurrentVersionTransition>\
            <NoncurrentDays>7</NoncurrentDays><StorageClass>GLACIER</StorageClass>\
            </NoncurrentVersionTransition></Rule>";
        assert_eq!(read(old_versions), None);
    }

    /// Archiving the backups is a good idea, and no reason to stop the tier.
    #[test]
    fn a_rule_for_another_folder_does_not_count() {
        let on = |prefix: &str| {
            let filter = format!("<Filter><Prefix>{prefix}</Prefix></Filter>");
            read(&rule(&filter, "<Days>30</Days>", "GLACIER")).is_some()
        };
        assert!(!on("prod/backups/") && !on("other/"));
        assert!(on("") && on("prod/") && on("prod/events/project=p/"));
        let tagged = "<Filter><Tag><Key>k</Key><Value>v</Value></Tag></Filter>";
        assert_eq!(read(&rule(tagged, "<Days>30</Days>", "GLACIER")), Some(30));
    }
}
