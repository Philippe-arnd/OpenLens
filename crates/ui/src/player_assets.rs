//! The replay player (rrweb Replayer, MIT, D-011) and its stylesheet, at
//! content-hashed, immutable URLs like the stylesheet (#579, #675): a new
//! release links new names, so the browser keeps them for a year.

/// The player script (`sdk/js/dist`, committed).
pub const PLAYER_JS: &str = include_str!("../../../sdk/js/dist/openlens-player.min.js");
/// The player's stylesheet.
pub const PLAYER_CSS: &str = include_str!("../../../sdk/js/dist/openlens-player.min.css");

/// The player script's file name under `/assets/player/`.
pub fn player_js_file() -> &'static str {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(|| crate::hashed_name(PLAYER_JS, "js"))
}

/// The player stylesheet's file name under `/assets/player/`.
pub fn player_css_file() -> &'static str {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(|| crate::hashed_name(PLAYER_CSS, "css"))
}

/// Where the replay pages load the player: `/assets/player/<hash>.js`.
pub fn player_js_src() -> &'static str {
    static SRC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SRC.get_or_init(|| format!("/assets/player/{}", player_js_file()))
}

/// Where the replay pages link its stylesheet: `/assets/player/<hash>.css`.
pub fn player_css_href() -> &'static str {
    static HREF: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HREF.get_or_init(|| format!("/assets/player/{}", player_css_file()))
}

#[cfg(test)]
mod tests {
    /// The click map hides the controls (`hidden`): the rule that shows
    /// them in a row must not win over it.
    #[test]
    fn the_hidden_parts_of_the_player_are_not_drawn() {
        let hidden = crate::CSS.find("#ol-player [hidden] { display: none; }");
        let shown = crate::CSS.rfind("#ol-player .ol-controls { display: flex;");
        assert!(shown.is_some() && hidden > shown, "{shown:?} {hidden:?}");
    }
}
