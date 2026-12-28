//! Where a slow Web Vital comes from (#467): what the SDK's attribution
//! says about the slow measurements of the worst pages. The guilty
//! elements (selectors), the part of the vital that weighs most (LCP's four
//! parts, INP's three) and the p75 per device class, with an `unknown` row
//! for measurements without one (#1008). However few they are: each has its
//! count (D-253).
//!
//! Events of an older SDK carry none of it: every list is then empty and
//! [`crate::vitals`] explains the vital as before.

use openlens_query::QueryEngine;
use serde::Serialize;

use crate::vitals::{VITALS_GUIDE, WORST_PAGES, over_good_sql, rating};
use crate::{Filters, Result, float, int, text};

/// A part of a vital, as the SDK sends it, and the cause it points to.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Phase {
    /// LCP or INP.
    pub vital: &'static str,
    /// The `$vital` property, without `$`.
    pub key: &'static str,
    /// In plain words.
    pub label: &'static str,
    /// Key of the cause in the knowledge table.
    pub cause: &'static str,
}

/// The parts of LCP and INP (web.dev, `docs/clean-room.md`).
pub const PHASES: &[Phase] = &[
    Phase {
        vital: "LCP",
        key: "ttfb",
        label: "waiting for the first byte",
        cause: "server",
    },
    Phase {
        vital: "LCP",
        key: "load_delay",
        label: "load delay (the element's resource starts downloading late)",
        cause: "load",
    },
    Phase {
        vital: "LCP",
        key: "load_time",
        label: "load time (the element's resource downloads)",
        cause: "heavy",
    },
    Phase {
        vital: "LCP",
        key: "render_delay",
        label: "render delay (loaded, not yet drawn)",
        cause: "render",
    },
    Phase {
        vital: "INP",
        key: "input_delay",
        label: "input delay (the page is busy when the visitor acts)",
        cause: "busy",
    },
    Phase {
        vital: "INP",
        key: "processing",
        label: "processing (the event handlers run)",
        cause: "handlers",
    },
    Phase {
        vital: "INP",
        key: "presentation",
        label: "presentation (drawing the next frame)",
        cause: "render",
    },
];

/// The device row of the measurements that carried no device class.
pub const UNKNOWN_DEVICE: &str = "unknown";

/// Elements listed per vital.
pub const TOP_ELEMENTS: usize = 5;

/// An element behind slow measurements of a vital on one of its worst pages.
#[derive(Debug, Clone, Serialize)]
pub struct Culprit {
    /// The page's path.
    pub path: String,
    /// A short CSS selector (no text).
    pub element: String,
    /// LCP: image, text, video or background; INP: pointer or keyboard.
    pub kind: Option<String>,
    /// LCP: the resource's path (no query string).
    pub resource: Option<String>,
    /// Slow measurements naming it.
    pub samples: i64,
}

/// A vital's p75 on one device class.
#[derive(Debug, Clone, Serialize)]
pub struct DeviceVital {
    /// LCP, INP or CLS.
    pub name: String,
    /// phone, tablet or desktop, or [`UNKNOWN_DEVICE`] when the
    /// measurement carried no device class.
    pub device: String,
    /// p75 on this device class.
    pub p75: f64,
    /// Measurements.
    pub samples: i64,
    /// good / needs-improvement / poor.
    pub rating: &'static str,
}

/// The part that weighs most in a vital's slow measurements.
#[derive(Debug, Clone, Serialize)]
pub struct PhaseShare {
    /// The `$vital` property (`load_delay`, …).
    pub key: &'static str,
    /// In plain words.
    pub label: &'static str,
    /// Share of the vital, 0-1.
    pub share: f64,
    /// Slow measurements that carried the parts.
    pub samples: i64,
}

/// The sum of each part of a vital, by `$vital` property.
pub type PartSums = Vec<(&'static str, f64)>;

/// What the attribution says, for every vital.
#[derive(Debug, Clone, Default)]
pub struct Attribution {
    /// Elements, most frequent first, per vital.
    pub culprits: Vec<(String, Culprit)>,
    /// Per vital: slow measurements with parts and the sum of each part.
    pub parts: Vec<(String, i64, PartSums)>,
    /// p75 per device class (`unknown` included), every group however
    /// small.
    pub devices: Vec<DeviceVital>,
    /// Where the slow first bytes went (#958), when one was slow.
    pub ttfb: Option<crate::ttfb::TtfbBreakdown>,
}

impl Attribution {
    /// The top elements of a vital, most frequent first.
    pub fn elements(&self, vital: &str) -> Vec<Culprit> {
        let mut v: Vec<Culprit> = self
            .culprits
            .iter()
            .filter(|(n, _)| n == vital)
            .map(|(_, c)| c.clone())
            .collect();
        v.sort_by(|a, b| {
            b.samples
                .cmp(&a.samples)
                .then_with(|| a.element.cmp(&b.element))
        });
        v.truncate(TOP_ELEMENTS);
        v
    }

    /// The part that weighs most, with its share and its measurements.
    pub fn heaviest_phase(&self, vital: &str) -> Option<(&'static Phase, PhaseShare)> {
        let (_, n, sums) = self.parts.iter().find(|(v, n, _)| v == vital && *n > 0)?;
        let total: f64 = sums.iter().map(|(_, s)| s.max(0.0)).sum();
        let (key, top) = sums.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
        if total <= 0.0 {
            return None;
        }
        let phase = PHASES.iter().find(|p| p.vital == vital && p.key == *key)?;
        Some((
            phase,
            PhaseShare {
                key: phase.key,
                label: phase.label,
                share: top / total,
                samples: *n,
            },
        ))
    }

    /// p75 per device class of a vital, slowest first and `unknown` last.
    /// No measurement with a device class (an older SDK sends none) means
    /// no split, rather than a lone `unknown` row.
    pub fn device_split(&self, vital: &str) -> Vec<DeviceVital> {
        let mut v: Vec<DeviceVital> = self
            .devices
            .iter()
            .filter(|d| d.name == vital)
            .cloned()
            .collect();
        if v.iter().all(|d| d.device == UNKNOWN_DEVICE) {
            return Vec::new();
        }
        v.sort_by(|a, b| {
            (a.device == UNKNOWN_DEVICE)
                .cmp(&(b.device == UNKNOWN_DEVICE))
                .then_with(|| b.p75.total_cmp(&a.p75))
        });
        v
    }
}

/// `$name`, `$value`, `$device`, the element, its kind and resource and
/// every part, for each `$vital` of the last 7 days, from the typed
/// columns (#449). Their values are bounded at write time as the patterns
/// that read them before: a hostile client cannot make a group key longer
/// than the SDK's caps.
fn facts(src: &str, w7: &str) -> String {
    let parts: String = PHASES
        .iter()
        .map(|p| format!(", vital_{k} AS {k}", k = p.key))
        .collect();
    format!(
        "SELECT vital_name AS name, vital_value AS v, path, vital_device AS device, \
                vital_el AS el, vital_kind AS kind, vital_res AS res{parts} \
         FROM {src} WHERE {w7} AND event = '$vital' AND {}",
        crate::vitals::waited()
    )
}

/// The slow measurements (rated worse than good) of LCP, INP and CLS on
/// their worst pages (the same pages as `vitals::pages`), then per vital
/// its most frequent elements (bounded) and the sum of each part.
fn attribution_sql(src: &str, w7: &str) -> String {
    let slow: Vec<String> = ["LCP", "INP", "CLS"]
        .iter()
        .filter_map(|n| VITALS_GUIDE.iter().find(|g| g.name == *n))
        .map(|g| {
            format!(
                "SELECT * FROM a WHERE name = '{n}' AND v > {good} AND path IN \
                 (SELECT path FROM g WHERE name = '{n}' ORDER BY over_good DESC, p75 DESC, path LIMIT {WORST_PAGES})",
                n = g.name,
                good = g.good
            )
        })
        .collect();
    let nulls: String = PHASES
        .iter()
        .map(|p| format!(", CAST(NULL AS DOUBLE) AS {}", p.key))
        .collect();
    let sums: String = PHASES
        .iter()
        .map(|p| format!(", sum({k}) AS {k}", k = p.key))
        .collect();
    let limit = TOP_ELEMENTS * WORST_PAGES * 3;
    format!(
        "WITH a AS ({facts}), \
         g AS (SELECT name, path, approx_percentile_cont(v, 0.75) AS p75, {over} AS over_good FROM a \
               WHERE name IN ('LCP', 'INP', 'CLS') AND v IS NOT NULL AND path IS NOT NULL \
               GROUP BY name, path), \
         s AS ({slow}) \
         SELECT * FROM (SELECT name, path, el, kind, res, count(*) AS n, CAST(0 AS BIGINT) AS timed{nulls} \
           FROM s WHERE el IS NOT NULL GROUP BY name, path, el, kind, res ORDER BY n DESC, el LIMIT {limit}) e \
         UNION ALL SELECT name, CAST(NULL AS VARCHAR) AS path, CAST(NULL AS VARCHAR) AS el, \
           CAST(NULL AS VARCHAR) AS kind, CAST(NULL AS VARCHAR) AS res, count(*) AS n, \
           count(ttfb) + count(input_delay) AS timed{sums} FROM s GROUP BY name",
        facts = facts(src, w7),
        over = over_good_sql(),
        slow = slow.join(" UNION ALL "),
    )
}

/// p75 of LCP, INP and CLS per device class, measurements without one
/// under [`UNKNOWN_DEVICE`]. Every group, however small: four rows per vital at most, since the typed
/// column only holds phone, tablet or desktop.
fn devices_sql(src: &str, w7: &str) -> String {
    format!(
        "SELECT name, device, approx_percentile_cont(v, 0.75) AS p75, count(*) AS samples FROM \
           (SELECT name, v, coalesce(device, '{UNKNOWN_DEVICE}') AS device FROM ({}) x) d \
         WHERE name IN ('LCP', 'INP', 'CLS') AND v IS NOT NULL \
         GROUP BY name, device",
        facts(src, w7)
    )
}

/// Read the attribution over a source already filtered by `f`'s parameters.
pub(crate) async fn attribution(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
) -> Result<Attribution> {
    let w7 = f.clause(7)?;
    let (attr_sql, dev_sql) = (attribution_sql(src, &w7), devices_sql(src, &w7));
    let (attr, dev, ttfb) = futures::join!(
        q.sql(project, &attr_sql),
        q.sql(project, &dev_sql),
        crate::ttfb::breakdown(q, project, src, f)
    );
    let mut out = Attribution {
        ttfb: ttfb?,
        ..Attribution::default()
    };
    for r in &attr?.rows {
        let Some(name) = text(r, "name") else {
            continue;
        };
        match (text(r, "path"), text(r, "el")) {
            (Some(path), Some(element)) => out.culprits.push((
                name,
                Culprit {
                    path,
                    element,
                    kind: text(r, "kind"),
                    resource: text(r, "res"),
                    samples: int(r, "n"),
                },
            )),
            _ => {
                let sums = PHASES
                    .iter()
                    .filter(|p| p.vital == name)
                    .map(|p| (p.key, float(r, p.key)))
                    .collect();
                out.parts.push((name, int(r, "timed"), sums));
            }
        }
    }
    out.devices = dev?
        .rows
        .iter()
        .filter_map(|r| {
            let name = text(r, "name")?;
            let p75 = float(r, "p75");
            Some(DeviceVital {
                rating: rating(&name, p75),
                device: text(r, "device")?,
                samples: int(r, "samples"),
                name,
                p75,
            })
        })
        .collect();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every part points to a cause the knowledge table has.
    #[test]
    fn every_phase_points_to_a_cause_of_its_vital() {
        for p in PHASES {
            let g = crate::vitals_guide(p.vital);
            assert!(
                g.is_some_and(|g| g.causes.iter().any(|c| c.key == p.cause)),
                "{} {} points to an unknown cause {}",
                p.vital,
                p.key,
                p.cause
            );
        }
    }

    fn dev(device: &str, p75: f64, samples: i64) -> DeviceVital {
        DeviceVital {
            name: "LCP".into(),
            device: device.into(),
            p75,
            samples,
            rating: rating("LCP", p75),
        }
    }

    /// The split shows every class, however few its measurements, and those
    /// without one as `unknown` (last, however slow): it adds up.
    #[test]
    fn the_device_split_adds_up_to_every_sample() {
        let a = Attribution {
            devices: vec![
                dev("desktop", 1500.0, 18),
                dev(UNKNOWN_DEVICE, 9000.0, 8),
                dev("phone", 4000.0, 28),
                dev("tablet", 6000.0, 1),
            ],
            ..Attribution::default()
        };
        let rows = a.device_split("LCP");
        let names: Vec<&str> = rows.iter().map(|d| d.device.as_str()).collect();
        assert_eq!(names, ["tablet", "phone", "desktop", UNKNOWN_DEVICE]);
        assert_eq!(rows[0].samples, 1, "its count says how little it weighs");
        let shown: i64 = rows.iter().map(|d| d.samples).sum();
        let all: i64 = a.devices.iter().map(|d| d.samples).sum();
        assert_eq!(shown, all);
        assert!(a.device_split("INP").is_empty());
    }

    /// An older SDK sends no device class: no split, rather than a lone
    /// `unknown` row.
    #[test]
    fn no_device_class_means_no_split() {
        let a = Attribution {
            devices: vec![dev(UNKNOWN_DEVICE, 3000.0, 58)],
            ..Attribution::default()
        };
        assert!(a.device_split("LCP").is_empty());
    }

    #[test]
    fn the_heaviest_part_comes_with_its_share_and_its_sample() {
        let sums = |d: f64| {
            vec![
                ("ttfb", 300.0),
                ("load_delay", d),
                ("load_time", 200.0),
                ("render_delay", 100.0),
            ]
        };
        let mut a = Attribution {
            parts: vec![("LCP".into(), 20, sums(3000.0))],
            ..Attribution::default()
        };
        let (cause, share, n) = a
            .heaviest_phase("LCP")
            .map(|(p, s)| (p.cause, s.share, s.samples))
            .unwrap_or_default();
        assert_eq!((cause, n), ("load", 20));
        assert!(share > 0.5);
        // Two measurements say it too, with their count (D-253).
        a.parts = vec![("LCP".into(), 2, sums(3000.0))];
        assert_eq!(a.heaviest_phase("LCP").map(|(_, s)| s.samples), Some(2));
        assert!(a.heaviest_phase("INP").is_none());
    }
}
