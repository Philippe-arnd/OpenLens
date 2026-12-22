//! The feature map's part of Ask's project brief: each feature with its
//! area, success event, cadence and stage, and the words its users call
//! it by (#1080, D-172) within a fixed budget, so the brief stays near
//! 1.5k tokens.

use openlens_featuremap::FeatureMap;

/// Features listed.
const FEATURES: usize = 60;
/// Characters of the users' words, all features together (about 400
/// tokens).
const WORDS_BUDGET: usize = 1_600;

/// The map's section of the brief, for map version `v`.
pub(super) fn section(m: &FeatureMap, v: i64) -> String {
    let mut s = format!(
        "\n## Feature map v{v}\nkey\tname\tarea\tsuccess event\tcadence\tstage (empty: live)\tusers say\n"
    );
    let (mut spent, mut left_out) = (0_usize, 0_usize);
    for x in m.features.iter().take(FEATURES) {
        let words = x.says.join(", ");
        let n = words.chars().count();
        let says = if spent + n <= WORDS_BUDGET {
            spent += n;
            words
        } else {
            left_out += 1;
            String::new()
        };
        s.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            x.key,
            x.name,
            x.area.as_deref().unwrap_or(""),
            x.success.as_deref().unwrap_or(""),
            x.cadence.as_deref().unwrap_or(""),
            x.stage.as_deref().unwrap_or(""),
            says
        ));
    }
    if m.features.len() > FEATURES {
        s.push_str(&format!(
            "({} features in all, the first {FEATURES} listed)\n",
            m.features.len()
        ));
    }
    if left_out > 0 {
        s.push_str(&format!(
            "(the users' words of {left_out} features are left out: the brief has no room for them)\n"
        ));
    }
    s.push_str(&format!(
        "roles: {}\n",
        m.roles
            .iter()
            .map(|r| r.key.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    ));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_feature_brings_its_words_within_the_budget() {
        let m = openlens_featuremap::parse(
            "features:\n  - key: scheduling\n    name: Scheduling\n    cadence: weekly\n    stage: beta\n    says: [\"my calendar\", agenda]\n  - key: export\n    name: Export\n",
        )
        .map
        .unwrap_or_default();
        let s = section(&m, 3);
        assert!(s.contains("## Feature map v3"), "{s}");
        assert!(
            s.contains("scheduling\tScheduling\t\t\tweekly\tbeta\tmy calendar, agenda\n"),
            "{s}"
        );
        assert!(s.contains("export\tExport\t\t\t\t\t\n"), "{s}");
        assert!(!s.contains("left out"), "{s}");

        // 60 features with 10 long words each: the words stop at the
        // budget, and the brief says so.
        let words: Vec<String> = (0..10).map(|i| format!("{i}{}", "w".repeat(39))).collect();
        let mut big = String::from("features:\n");
        for k in 0..70 {
            big.push_str(&format!(
                "  - key: f{k}\n    name: F{k}\n    says: [{}]\n",
                words.join(", ")
            ));
        }
        let m = openlens_featuremap::parse(&big).map.unwrap_or_default();
        assert_eq!(m.features.len(), 70);
        let s = section(&m, 1);
        let said = s.matches(&words[0]).count();
        assert!(said > 0 && said < FEATURES, "{said} features with words");
        let spent: usize = s
            .lines()
            .filter_map(|l| l.split('\t').nth(6))
            .filter(|w| w.contains(&words[0]))
            .map(|w| w.chars().count())
            .sum();
        assert!(spent <= WORDS_BUDGET, "{spent}");
        assert!(s.contains("are left out"), "{s}");
        assert!(s.contains("70 features in all"), "{s}");
    }
}
