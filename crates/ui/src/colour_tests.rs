//! The colours with one meaning and their icons (#1295): they are read from
//! the stylesheet that is served, so a changed token is checked as it ships.

use crate::icons::ICONS;

/// Linear red, green and blue.
type Rgb = [f64; 3];

fn linear(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn encoded(v: f64) -> f64 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// The two values of a `light-dark()` token of the stylesheet.
fn token(name: &str) -> [&'static str; 2] {
    let start = format!("--{name}:");
    let rest = crate::CSS
        .split(start.as_str())
        .nth(1)
        .unwrap_or_else(|| panic!("no {start}"));
    let line = rest.split(';').next().unwrap_or_default().trim();
    let both = line
        .strip_prefix("light-dark(")
        .and_then(|v| v.strip_suffix(')'))
        .unwrap_or_else(|| panic!("{start} is not a light-dark(): {line}"));
    let (light, dark) = both
        .split_once(',')
        .unwrap_or_else(|| panic!("{start} has one value"));
    [light.trim(), dark.trim()]
}

/// `#rrggbb`, or a near-grey `oklch()`: its luminance is its lightness
/// cubed, and its faint hue does not move a contrast.
fn colour(value: &str) -> Rgb {
    if let Some(hex) = value.strip_prefix('#') {
        return [0, 2, 4].map(|i| {
            let part = u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or_else(|e| panic!("{e}"));
            linear(f64::from(part) / 255.0)
        });
    }
    let lightness: f64 = value
        .strip_prefix("oklch(")
        .and_then(|v| v.split('%').next())
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| panic!("a colour we cannot read: {value}"));
    [(lightness / 100.0).powi(3); 3]
}

/// `top` at the strength `alpha` over `under`, as a browser draws it.
fn over(top: Rgb, under: Rgb, alpha: f64) -> Rgb {
    [0, 1, 2].map(|i| linear(alpha * encoded(top[i]) + (1.0 - alpha) * encoded(under[i])))
}

/// WCAG's contrast ratio.
fn contrast(a: Rgb, b: Rgb) -> f64 {
    let luminance = |c: Rgb| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn every_colour_of_meaning_stands_out_in_light_and_dark() {
    let tint: f64 = crate::CSS
        .split("--state-tint:")
        .nth(1)
        .and_then(|r| r.split('%').next())
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or_else(|| panic!("no --state-tint"));
    let (card, page) = (token("surface"), token("bg"));
    let text = [
        "use-text",
        "better-text",
        "close-text",
        "worse-text",
        "lost-text",
    ];
    let shapes = ["use", "better", "close", "worse", "lost", "ring"];
    let all = text
        .iter()
        .map(|n| (n, 4.5))
        .chain(shapes.iter().map(|n| (n, 3.0)));
    for (name, least) in all {
        for (i, scheme) in ["light", "dark"].into_iter().enumerate() {
            let c = colour(token(name)[i]);
            for (place, value) in [("card", card[i]), ("page", page[i])] {
                let under = colour(value);
                let plain = contrast(c, under);
                assert!(plain >= least, "--{name}, {scheme}, {place}: {plain:.2}");
                let tinted = contrast(c, over(c, under, tint / 100.0));
                assert!(
                    tinted >= least,
                    "--{name}, {scheme}, on its tint on the {place}: {tinted:.2}"
                );
            }
        }
    }
}

/// Better, too close to call and worse differ without their colour.
#[test]
fn the_three_states_have_three_icons() {
    let body = |name: &str| {
        ICONS
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, b)| *b)
            .unwrap_or_else(|| panic!("no icon {name}"))
    };
    let [better, close, worse] = ["circle-check", "circle-equal", "circle-alert"].map(body);
    assert!(better != close && close != worse && better != worse);
}

/// Rule 24: the comment above each icon is its Lucide name, and
/// `ATTRIBUTION.md` lists it.
#[test]
fn every_icon_is_listed_in_the_attribution() {
    let list = include_str!("../../../ATTRIBUTION.md")
        .lines()
        .find(|l| l.contains("crates/ui/src/icons.rs"))
        .unwrap_or_else(|| panic!("the icons have no line in ATTRIBUTION.md"));
    let names: Vec<&str> = include_str!("icons.rs")
        .lines()
        .filter_map(|l| l.strip_prefix("    // "))
        .filter(|n| !n.contains(' '))
        .collect();
    assert_eq!(names.len(), ICONS.len(), "an icon without its Lucide name");
    for name in names {
        assert!(list.contains(&format!("`{name}`")), "{name} is not listed");
    }
    for (i, (name, _)) in ICONS.iter().enumerate() {
        assert!(
            !ICONS[i + 1..].iter().any(|(n, _)| n == name),
            "two icons are called {name}"
        );
    }
}
