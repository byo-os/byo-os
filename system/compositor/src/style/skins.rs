//! What classes such as `skin-button` stand for without a theme. Daemons write the ones that are here instead
//! of what they look like, so a theme can change that. See `THEMES.md`.
//!
//! What has several states has a skin for each, such as `button-hover`. These come after the first, and only
//! have what is different then.

use std::collections::HashMap;
use std::sync::LazyLock;

/// Of controls, menus, fields, the panel and the dock
const WIDGETS: &[(&str, &str)] = &[
    (
        "button",
        "rounded-control border bg-control border-control-line relief-[0.1] shadow-sm \
         transition-colors duration-150 inside-fg-normal",
    ),
    ("button-hover", "bg-control-hover border-control-hover-line"),
    (
        "button-pressed",
        "bg-control-pressed border-control-pressed relief-0 shadow-none",
    ),
    (
        "button-disabled",
        "bg-control border-control relief-0 shadow-none opacity-50",
    ),
    ("button-focus", "ring-3 ring-accent/70"),
    ("button-primary", "bg-accent border-accent-line"),
    (
        "button-primary-hover",
        "bg-accent-hover border-accent-hover-line",
    ),
    (
        "button-primary-pressed",
        "bg-accent-pressed border-accent-pressed relief-0 shadow-none",
    ),
    (
        "button-primary-disabled",
        "bg-accent border-accent relief-0 shadow-none opacity-50",
    ),
    ("button-danger", "bg-danger border-danger-line"),
    (
        "button-danger-hover",
        "bg-danger-hover border-danger-hover-line",
    ),
    (
        "button-danger-pressed",
        "bg-danger-pressed border-danger-pressed relief-0 shadow-none",
    ),
    (
        "button-danger-disabled",
        "bg-danger border-danger relief-0 shadow-none opacity-50",
    ),
    (
        "button-ghost",
        "bg-transparent border-transparent relief-0 shadow-none inside-fg-inherit",
    ),
    ("button-ghost-hover", "bg-hover border-hover"),
    ("button-ghost-pressed", "bg-control border-control"),
    ("button-ghost-disabled", "opacity-50"),
    ("button-row", "rounded-control"),
    ("button-row-hover", "bg-hover"),
    ("button-row-pressed", "bg-hover"),
    ("button-row-disabled", "opacity-50"),
    ("button-row-label", "text-fg"),
    ("button-row-label-pressed", ""),
    ("button-row-label-disabled", "text-fg/40"),
    ("button-sign", "bg-fg"),
    ("button-sign-disabled", "bg-fg/40"),
    ("button-label", "font-medium text-fg"),
    ("button-label-pressed", ""),
    ("button-label-disabled", "text-fg/40"),
    ("button-primary-label", "text-on-accent"),
    ("button-primary-label-disabled", "text-on-accent/40"),
    ("button-danger-label", "text-on-danger"),
    ("button-danger-label-disabled", "text-on-danger/40"),
    ("button-ghost-label", ""),
    ("button-ghost-label-disabled", "text-fg/40"),
    ("focus-ring", "ring-3 ring-accent/70"),
    ("control-label", "text-fg"),
    ("control-label-disabled", "text-fg/40"),
    ("checkbox", "rounded-check border-2 border-line-strong"),
    ("checkbox-hover", "border-fg-muted"),
    ("checkbox-on", "bg-accent border-accent"),
    ("checkbox-on-hover", "bg-accent-hover border-accent-hover"),
    ("checkbox-disabled", "opacity-50"),
    (
        "checkbox-mixed",
        "w-[8px] h-[2px] rounded-full bg-on-accent",
    ),
    (
        "checkbox-sign",
        "w-[4.75px] h-[7.5px] border-r-[1.75px] border-b-[1.75px] border-on-accent rotate-45 \
         -translate-y-px",
    ),
    // As high as the knob, with the space around it
    (
        "slider-track",
        "h-1 my-1.5 rounded-full bg-control few-colors:bg-fg/50",
    ),
    ("slider-fill", "rounded-full bg-accent"),
    ("slider-fill-hover", "bg-accent-hover"),
    // With `from`, and what is before the knob and after it, for themes with a gap next to it
    ("slider-fill-part", ""),
    ("slider-done", "hidden"),
    ("slider-done-plain", ""),
    ("slider-rest", "hidden"),
    (
        "slider-knob",
        "self-center w-4 h-4 -ms-2 rounded-full bg-white border border-line-strong/50 shadow-sm",
    ),
    ("slider-face", ""),
    ("slider-grip", ""),
    (
        "slider-mark",
        "self-center w-0.5 h-2.5 -ms-px rounded-full bg-fg-faint",
    ),
    // On top of these, if it has ticks that it can point at
    ("slider-knob-ticks", ""),
    ("slider-face-ticks", ""),
    ("slider-grip-ticks", ""),
    ("slider-ticks", "hidden"),
    ("slider-tick", ""),
    ("scroll-track", "rounded-full bg-raised/50"),
    ("scroll-track-idle", "rounded-full"),
    ("scroll-track-empty", ""),
    // Behind all of one that is always there
    ("scroll-bar", ""),
    ("scroll-bar-horizontal", ""),
    ("scroll-thumb", "rounded-full bg-fg/30"),
    ("scroll-thumb-hover", "bg-fg/50"),
    ("scroll-thumb-pressed", "bg-fg/60"),
    ("scroll-thumb-hidden", "bg-fg/0"),
    ("scroll-grip", "hidden"),
    ("scroll-grip-horizontal", ""),
    ("scroll-corner", ""),
    ("scroll-button", "bg-raised/50"),
    ("scroll-button-horizontal", ""),
    ("scroll-button-pressed", "bg-control-pressed"),
    ("scroll-button-disabled", ""),
    ("scroll-sign-up", ""),
    ("scroll-sign-down", ""),
    ("scroll-sign-left", ""),
    ("scroll-sign-right", ""),
    ("scroll-sign-disabled", "opacity-50"),
    // Those that go sideways, on top of the others, if they are always there
    ("scroll-track-horizontal", ""),
    ("scroll-thumb-horizontal", ""),
    ("scroll-knob", "rounded-control bg-control edge-raised"),
    ("scroll-knob-pressed", ""),
    ("scroll-anchor", "rounded-sm bg-control edge-raised"),
    (
        "scroll-sign",
        "w-[6px] h-[6px] border-r-[1.5px] border-b-[1.5px] border-fg-muted",
    ),
    ("control-disabled", "opacity-50"),
    (
        "bubble",
        "rounded-full bubble mirror-160 film-60 bg-control/50 inside-fg-normal",
    ),
    ("bubble-solid", "bg-raised/90 shadow-md inside-fg-normal"),
    (
        "bubble-disabled",
        "bg-transparent bubble-0 border border-line/60",
    ),
    ("bubble-solid-disabled", "bg-raised/70"),
    ("bubble-accent", "bg-accent mirror-60 film-20"),
    ("bubble-danger", "bg-danger mirror-60 film-20"),
    (
        "bubble-quiet",
        "bg-black/15 dark:bg-black/45 mirror-50 film-20",
    ),
    // Around a picture or page that one looks at or works on
    ("canvas", "bg-control/30"),
    // Controllers of games on the screen: round buttons and sticks, what sticks and so on lie in, and the cross with its four arms
    // and its middle. Those with `over` come on top of these if it is on top of a game.
    (
        "controller-button",
        "bubble mirror-100 film-80 bg-control inside-fg-normal",
    ),
    ("controller-button-pressed", "bg-control-pressed scale-95"),
    (
        "controller-button-over",
        "mirror-50 film-100 bg-black/30 border border-white/25 inside-fg-white",
    ),
    (
        "controller-button-over-pressed",
        "bg-white/75 border-white/80 scale-95 inside-fg-black",
    ),
    ("controller-label-over", ""),
    (
        "controller-well",
        "bg-black/10 dark:bg-black/30 border border-line-faint",
    ),
    (
        "controller-well-over",
        "bg-black/20 dark:bg-black/20 border-white/25",
    ),
    (
        "controller-cross",
        "bubble mirror-100 film-80 bg-control inside-fg-normal",
    ),
    (
        "controller-cross-over",
        "mirror-50 film-100 bg-black/30 inside-fg-white",
    ),
    ("controller-arm", ""),
    ("controller-arm-pressed", "bg-fg/20"),
    ("controller-arm-over", ""),
    ("controller-arm-over-pressed", "bg-white/75 inside-fg-black"),
    ("controller-middle", ""),
    ("controller-middle-over", ""),
    // Around what has the focus while someone uses a controller without a game
    (
        "controller-focus",
        "border-2 border-accent bubble-200 dark:bubble-250 drop-shadow-[0px_0px_8px_accent]",
    ),
    // Together with it once its arrows are for that, such as to move a slider
    ("controller-focus-entered", "border-4 bg-accent/15"),
    // The keyboard on the screen, its keys, those that type nothing, the one that does what the field is for, and the letter
    // above a finger
    (
        "keyboard",
        "bg-surface border-t border-line shadow-lg inside-fg-normal",
    ),
    // On top of it where it isn't at the edge of the screen: floating, at one side, or in two parts
    (
        "keyboard-loose",
        "rounded-2xl border border-line overflow-clip shadow-xl",
    ),
    (
        "keyboard-key",
        "rounded-lg bg-raised dark:bg-control border border-control-line shadow-sm inside-fg-normal",
    ),
    (
        "keyboard-key-special",
        "bg-control dark:bg-control/50 shadow-none",
    ),
    (
        "keyboard-key-pressed",
        "bg-control-pressed dark:bg-control-pressed shadow-none",
    ),
    (
        "keyboard-key-primary",
        "bg-accent dark:bg-accent border-accent-line",
    ),
    (
        "keyboard-key-primary-pressed",
        "bg-accent-pressed dark:bg-accent-pressed border-accent-pressed shadow-none",
    ),
    (
        "keyboard-preview",
        "rounded-xl bg-raised border border-line shadow-lg inside-fg-normal",
    ),
    // What a notification offers
    (
        "card-button",
        "rounded bg-control inside-fg-normal few-colors:ring-1 few-colors:ring-line-strong",
    ),
    ("card-button-label", "text-fg"),
    // Control Center: what one presses there, what is on, and what is on top of it while it is pressed, round buttons, boxes
    // around sliders, those around rows in the window of a desktop, and the lines between these
    (
        "tile",
        "bubble mirror-160 film-60 bg-control/50 inside-fg-normal",
    ),
    ("tile-on", "bg-accent mirror-60 film-20"),
    ("tile-pressed", "bg-black/15 dark:bg-white/15"),
    (
        "tile-button",
        "bubble mirror-160 film-60 bg-control/50 inside-fg-normal",
    ),
    (
        "tile-box",
        "bubble mirror-160 film-60 bg-control/50 inside-fg-normal",
    ),
    (
        "tile-group",
        "px-3 py-1 rounded-2xl bubble mirror-160 film-60 bg-control/50 inside-fg-normal",
    ),
    ("tile-line", "hidden"),
    // Widgets often have a color of their own on top of this one.
    (
        "widget",
        "bg-linear-to-b from-[#f9fafd] to-[#e6eaf3] dark:from-[#353945] dark:to-[#262932] border border-black/10 dark:border-white/10 relief-[0.25] shadow-md",
    ),
    ("widget-shape", "rounded-[20px]"),
    // The round buttons at the corners of one while widgets are changed
    (
        "widget-corner",
        "w-6 h-6 rounded-full bg-control border border-line relief-[0.1] shadow-md",
    ),
    // What one pulls down from the top of a phone. With less, all of it is gray if something bright is behind it.
    (
        "pull-down",
        "bg-surface/95 dark:bg-surface/99 contrast-more:bg-surface backdrop-blur-[24px] \
         shadow-lg",
    ),
    // Around a picture of something, such as a theme that one can choose: always 2 pixels, with a border or padding
    ("picture", "rounded-lg border-2 border-line"),
    ("picture-chosen", "border-accent"),
    // What isn't in a toolbar, such as a key of the calculator, if the theme has nothing around bubbles
    ("bubble-raised", ""),
    (
        "bubble-back",
        "rounded-full transition-all duration-150 bg-control-hover/0 bubble-0",
    ),
    ("bubble-hover", "bg-control-hover/40"),
    ("bubble-pressed", "bg-control-hover/80"),
    (
        "bubble-selected",
        "bg-accent/25 multicolor:bg-control-hover/60 multicolor:light:bg-raised/80 bubble \
         film-60",
    ),
    ("bubble-toned-hover", "bg-white/15"),
    ("bubble-toned-pressed", "bg-black/25"),
    ("bubble-label", "font-medium text-fg"),
    ("bubble-label-disabled", "text-fg/35"),
    ("bubble-accent-label", "text-on-accent"),
    ("bubble-danger-label", "text-on-danger"),
    (
        "group",
        "rounded-full bubble mirror-160 film-60 bg-hover inside-fg-normal",
    ),
    ("group-lines", "bg-control/50"),
    ("group-solid", "bg-raised/90 shadow-md"),
    (
        "group-disabled",
        "bg-transparent bubble-0 border border-line/60",
    ),
    ("group-solid-disabled", "bg-raised/70"),
    // Around buttons that are all disabled, although the group isn't
    ("group-idle", ""),
    ("group-item", "rounded-full"),
    ("group-line", "bg-line"),
    // Behind a button in a group, on top of `bubble-back`: where it is in that
    ("group-first", ""),
    ("group-last", ""),
    ("group-only", ""),
    // The same for each of them, before these, and for one that is selected, after all others
    ("group-back", ""),
    ("group-selected", ""),
    // A page whose title is right below the toolbar: more space where that has a color or an edge of its own
    ("page-top", ""),
    // Back and Forward, with `navigation-look=round`: around both, each of them, and what is around its arrow
    (
        "navigation",
        "p-[2px] gap-[1px] rounded-full bg-control border border-control-line",
    ),
    ("navigation-button", "rounded-full bg-accent"),
    ("navigation-button-hover", "bg-accent-hover"),
    ("navigation-button-pressed", "bg-accent-pressed"),
    ("navigation-button-disabled", "bg-fg/20"),
    ("navigation-arrow", ""),
    ("navigation-sign", "bg-on-accent"),
    ("navigation-sign-disabled", "bg-raised"),
    (
        "select",
        "rounded-control border bg-control border-control-line relief-[0.1] shadow-sm \
         transition-colors duration-150 inside-fg-normal",
    ),
    ("select-hover", "bg-control-hover border-control-hover-line"),
    (
        "select-disabled",
        "bg-control/40 border-control/40 relief-0 shadow-none",
    ),
    // In a toolbar, on top of `bubble`
    ("select-bubble", ""),
    ("select-bubble-hover", "bg-control-hover/60"),
    ("select-button", ""),
    ("select-label", ""),
    ("select-list", ""),
    ("select-list-item", ""),
    ("select-focus", "ring-3 ring-accent/70"),
    ("select-sign-up", "hidden"),
    ("select-sign-disabled", ""),
    (
        "select-sign",
        "w-[6px] h-[6px] border-r-[1.5px] border-b-[1.5px] border-fg-muted rotate-45 \
         -translate-y-[1.5px]",
    ),
    (
        "row-sign",
        "w-[6px] h-[6px] border-r-[1.5px] border-b-[1.5px] border-fg-muted -rotate-45 rtl:rotate-135",
    ),
    ("row-sign-open", "rotate-45 rtl:rotate-45"),
    ("row-sign-minus", "hidden"),
    ("row-sign-plus", "hidden"),
    (
        "switch",
        "rounded-full bg-line-strong/60 transition-colors duration-150",
    ),
    ("switch-hover", "bg-line-strong/80"),
    ("switch-on", "bg-accent"),
    ("switch-on-hover", "bg-accent-hover"),
    (
        "switch-knob",
        "rounded-full bg-white shadow-sm transition-transform duration-150",
    ),
    ("switch-knob-on", ""),
    (
        "switch-button",
        "rounded-control border bg-control border-control-line relief-[0.1] shadow-sm \
         transition-colors duration-150",
    ),
    (
        "switch-button-on",
        "bg-control-pressed border-control-pressed relief-0 shadow-none",
    ),
    (
        "switch-button-pressed",
        "bg-control-pressed border-control-pressed relief-0 shadow-none",
    ),
    (
        "switch-led",
        "rounded-full rounded-always bg-fg/25 transition-colors duration-150",
    ),
    (
        "switch-led-on",
        "bg-accent shadow-[0px_0px_4px_0px_rgba(96,165,250,0.7)]",
    ),
    (
        "form-group",
        "rounded-xl bg-raised border border-line px-4 py-1",
    ),
    ("form-group-head", "w-full"),
    ("second-label", "text-fg-muted"),
    // The same for titles of windows and groups
    ("second-title", ""),
    ("window-label", "text-fg-muted"),
    ("window-label-active", ""),
    ("form-group-title", "font-semibold text-fg"),
    ("form-group-note", "text-fg-muted"),
    ("form-row", "gap-4 py-2 min-h-[48px]"),
    (
        "form-row-held",
        "bg-raised shadow-xl ring-1 ring-line rounded-lg",
    ),
    ("form-grip", "bg-fg-faint"),
    ("form-separator", "bg-line"),
    ("form-label", "text-fg"),
    ("form-note", "text-fg-muted"),
    ("radio", "rounded-full border-2 border-line-strong"),
    ("radio-hover", "border-fg-muted"),
    ("radio-on", "border-accent bg-accent"),
    ("radio-on-hover", "border-accent-hover bg-accent-hover"),
    ("radio-sign", "w-1.5 h-1.5 rounded-full bg-on-accent"),
    (
        "segmented",
        "p-[2px] rounded-control bg-control inside-fg-normal few-colors:ring-1 few-colors:ring-line-strong",
    ),
    (
        "segmented-item",
        "rounded-concentric border bg-control-hover/0 border-control-hover/0 transition-colors \
         duration-150",
    ),
    (
        "segmented-hover",
        "bg-control-hover/60 border-control-hover/60",
    ),
    (
        "segmented-selected",
        "bg-raised border-control-line dark:bg-line-strong dark:border-line-strong shadow-sm",
    ),
    // The one at the start and at the end, on top of these
    ("segmented-first", ""),
    ("segmented-last", ""),
    ("segmented-label", "font-medium text-fg-muted"),
    ("segmented-label-hover", "text-fg"),
    ("segmented-label-selected", "text-fg"),
    (
        "tab-bar",
        "p-[2px] rounded-control bg-control inside-fg-normal few-colors:ring-1 few-colors:ring-line-strong",
    ),
    (
        "tab",
        "rounded-concentric border bg-control-hover/0 border-control-hover/0 transition-colors \
         duration-150",
    ),
    ("tab-hover", "bg-control-hover/60 border-control-hover/60"),
    (
        "tab-selected",
        "bg-raised border-control-line dark:bg-line-strong dark:border-line-strong shadow-sm",
    ),
    // Around the selected one, which goes 2 px into its page: with `mb-px`, it only covers one line.
    ("tab-front", ""),
    ("tab-first", ""),
    ("tab-last", ""),
    ("tab-label", "font-medium text-fg-muted"),
    ("tab-label-hover", "text-fg"),
    ("tab-label-selected", "text-fg"),
    ("tab-left", "hidden"),
    ("tab-left-hover", ""),
    ("tab-left-selected", ""),
    ("tab-right", "hidden"),
    ("tab-right-hover", ""),
    ("tab-right-selected", ""),
    // Tabs of an app at the bottom of a phone
    ("bottom-bar", "bg-raised border-t border-line-faint"),
    ("bottom-bar-item", ""),
    ("bottom-bar-item-selected", ""),
    (
        "stepper",
        "rounded-control border bg-control border-control-line relief-[0.1] shadow-sm \
         inside-fg-normal",
    ),
    ("stepper-disabled", "border-control relief-0 shadow-none"),
    ("stepper-button", ""),
    ("stepper-button-hover", "bg-control-hover"),
    ("stepper-sign", "rounded-full bg-fg"),
    ("stepper-sign-disabled", "bg-fg-faint"),
    ("stepper-value", ""),
    ("stepper-side", ""),
    ("stepper-arrow", "w-[7px] h-[4px]"),
    (
        "stepper-arrow-up",
        "bg-[conic-gradient(from_131.4deg_at_50%_0%,transparent_0%,fg_1.5%,fg_25.5%,transparent_27%_100%)]",
    ),
    (
        "stepper-arrow-down",
        "bg-[conic-gradient(from_311.4deg_at_50%_100%,transparent_0%,fg_1.5%,fg_25.5%,transparent_27%_100%)]",
    ),
    ("stepper-arrow-disabled", "opacity-50"),
    (
        "dial-knob",
        "rounded-full rounded-always border bg-raised border-control-line relief-[0.25] shadow-sm",
    ),
    ("dial-knob-hover", "border-control-hover-line"),
    ("dial-knob-pressed", "border-control-hover-line"),
    ("dial-mark", "rounded-full bg-fg"),
    ("dial-tick", "rounded-full bg-line-strong"),
    ("dial-tick-on", "bg-accent"),
    ("dial-value", "text-fg-muted"),
    ("spinner-spoke", "rounded-full bg-fg"),
    ("status-light", "rounded-full rounded-always"),
    ("status-light-good", "bg-success"),
    ("status-light-warning", "bg-warning"),
    ("status-light-bad", "bg-danger"),
    ("status-light-info", "bg-accent"),
    ("status-light-off", "border-[1.5px] border-fg-faint"),
    (
        "help-button",
        "rounded-full rounded-always border bg-control border-control-line relief-[0.1] shadow-sm \
         transition-colors duration-150 inside-fg-normal",
    ),
    (
        "help-button-hover",
        "bg-control-hover border-control-hover-line",
    ),
    (
        "help-button-pressed",
        "bg-control-pressed border-control-pressed relief-0 shadow-none",
    ),
    (
        "help-button-disabled",
        "bg-control border-control relief-0 shadow-none opacity-50",
    ),
    ("help-button-label", "font-medium text-fg"),
    ("help-button-label-disabled", "text-fg/40"),
    ("link", "text-accent underline"),
    ("link-visited", "light:text-purple-700 dark:text-purple-400"),
    ("link-hover", "text-accent-hover"),
    ("link-pressed", "text-accent-pressed"),
    ("link-disabled", "text-fg/40 no-underline"),
    ("link-term", "text-fg underline"),
    ("link-term-visited", ""),
    ("link-term-hover", "text-accent"),
    ("link-term-pressed", "text-accent-pressed"),
    ("link-term-disabled", "text-fg/40 no-underline"),
    (
        "progress-track",
        "rounded-full bg-control few-colors:bg-fg/50",
    ),
    ("progress-fill", "rounded-full bg-accent"),
    ("progress-fill-error", "bg-danger"),
    ("progress-rest", "hidden"),
    ("progress-fill-paused", "bg-fg-faint"),
    ("alert", "bg-surface"),
    ("list", ""),
    ("list-header", "border-b border-line"),
    ("list-header-cell", ""),
    ("list-header-cell-selected", ""),
    ("list-header-line", "bg-line"),
    // As `side-item-selected-inside`
    ("list-selected-inside", ""),
    ("list-item", "rounded-item"),
    // Muted text can hardly be read on it, so it is made of `fg` there.
    ("list-selected", "bg-selected inside-fg-fg"),
    ("list-selected-inactive", "bg-selected-inactive"),
    ("grid-item", "rounded-lg"),
    // On top of `list-selected`
    ("grid-selected", ""),
    ("document-tab-bar", ""),
    ("document-tab-bar-side", "border-r border-line"),
    ("document-tab", "rounded-lg"),
    ("document-tab-hover", "bg-hover"),
    (
        "document-tab-selected",
        "bg-control few-colors:ring-1 few-colors:ring-line-strong",
    ),
    ("document-tab-button", "rounded-lg"),
    ("document-tab-button-hover", "bg-hover"),
    ("document-tab-sign", "rounded-md"),
    ("document-tab-sign-hover", "bg-control-hover"),
    (
        "document-tab-dragged",
        "rounded-lg bg-control border border-control-line shadow-lg",
    ),
    // Those next to a toolbar, with `variant=bubble`. The first is behind the active one, and moves.
    (
        "document-tab-bubble",
        "rounded-full bubble mirror-160 film-60 bg-control/50 inside-fg-normal",
    ),
    (
        "document-tab-bubble-solid",
        "bg-raised/90 shadow-md inside-fg-normal",
    ),
    (
        "document-tab-bubble-item",
        "rounded-full transition-colors duration-150",
    ),
    ("document-tab-bubble-hover", "bg-control-hover/40"),
    (
        "document-tab-bubble-dragged",
        "rounded-full bg-raised/95 border border-control-line shadow-lg",
    ),
    ("separator", "bg-line"),
    ("toolbar", ""),
    // What is only read there, such as how large something is shown
    // The name of something in a toolbar, below it
    ("toolbar-caption", "text-xs text-fg-muted"),
    ("toolbar-caption-disabled", "text-fg/35"),
    (
        "toolbar-label",
        "rounded-full bg-raised/90 shadow-md bubble mirror-160 film-60",
    ),
    // Behind a toolbar with content below it, and half as high again: it only fades where the toolbar ends.
    (
        "toolbar-shade",
        "bg-linear-to-b from-control/70 via-control/70 via-67% to-control/0",
    ),
    (
        "menu",
        "p-menu rounded-menu bg-raised/90 dark:bg-raised/97 contrast-more:bg-raised \
         backdrop-blur-[8px] bubble dark:bubble-200 mirror-150 dark:mirror-200 film-60 \
         dark:film-40 ripple shadow-xl",
    ),
    // What fingers move the ends of a selection with, and what shows the text below them
    ("text-grip", "bg-accent"),
    (
        "text-loupe",
        "rounded-2xl bg-surface border border-line shadow-lg",
    ),
    ("menu-plain", "backdrop-blur-[0px] bubble-0 ripple-0"),
    ("menu-item", "rounded-concentric-item"),
    (
        "menu-item-active",
        // Letters on dots are hard to read, so it is reversed in black and white.
        "bg-highlight bubble dark:bubble-250 film-80 no-grays:bg-fg no-grays:bubble-0 \
         no-grays:inside-fg-surface",
    ),
    ("menu-item-plain", "bubble-0"),
    ("menu-item-label", "text-fg"),
    ("menu-item-label-danger", "text-danger"),
    ("menu-item-label-disabled", "text-fg-faint"),
    ("menu-item-label-active", "no-grays:text-surface"),
    ("menu-item-keys", "text-fg-muted"),
    ("menu-item-keys-disabled", "text-fg-faint"),
    ("menu-item-keys-active", "no-grays:text-surface"),
    (
        "menu-arrow",
        "w-[4px] h-[7px] bg-[conic-gradient(from_221.4deg_at_100%_50%,transparent_0%,fg_1.5%,fg_25.5%,transparent_27%_100%)]",
    ),
    (
        "menu-arrow-active",
        "bg-[conic-gradient(from_221.4deg_at_100%_50%,transparent_0%,on-accent_1.5%,on-accent_25.5%,transparent_27%_100%)] \
         no-grays:bg-[conic-gradient(from_221.4deg_at_100%_50%,transparent_0%,surface_1.5%,surface_25.5%,transparent_27%_100%)]",
    ),
    ("menu-arrow-disabled", "opacity-50"),
    ("menu-separator", "h-px mx-item my-menu bg-line"),
    // The title of a menu that stays on the screen, and what closes it
    ("menu-title", "rounded-concentric-item"),
    ("menu-title-label", "text-fg"),
    ("menu-title-close", "rounded"),
    (
        "field",
        "rounded-control border bg-field border-line inside-fg-normal",
    ),
    ("field-focus", "border-accent"),
    ("field-disabled", "opacity-50"),
    // On top of these, if what is in it isn't right
    ("field-wrong", "border-danger ring-1 ring-danger"),
    (
        "token",
        "rounded-full border border-accent/30 bg-accent/15 inside-fg-normal",
    ),
    ("token-selected", "bg-accent border-accent"),
    ("token-wrong", "bg-danger/15 border-danger/40"),
    ("token-label", "text-fg"),
    ("token-label-selected", "text-on-accent"),
    ("token-label-wrong", "text-danger"),
    (
        "field-inline",
        "rounded-check border-2 border-accent bg-raised inside-fg-normal",
    ),
    (
        "field-bubble",
        "rounded-full bubble mirror-160 film-60 bg-field/60 inside-fg-normal",
    ),
    ("field-bubble-focus", "bg-field border border-accent"),
    // On top of these, if it is for searching
    ("field-search", ""),
    ("field-search-focus", ""),
    (
        "well",
        "rounded-control border border-control-line bg-control inside-fg-normal",
    ),
    (
        "well-active",
        "border-accent bg-control-pressed ring-2 ring-accent",
    ),
    ("well-disabled", "opacity-50"),
    (
        "well-bubble-active",
        "bg-control-hover/60 ring-2 ring-accent",
    ),
    (
        "font-well",
        "rounded-control border border-control-line bg-control relief-[0.1] shadow-sm \
         inside-fg-normal",
    ),
    (
        "font-well-hover",
        "border-control-hover-line bg-control-hover",
    ),
    (
        "font-well-active",
        "border-accent bg-control-pressed ring-2 ring-accent relief-0 shadow-none",
    ),
    ("font-well-disabled", "opacity-50 relief-0 shadow-none"),
    (
        "location-well",
        "rounded-control border border-control-line bg-control relief-[0.1] shadow-sm \
         inside-fg-normal",
    ),
    (
        "location-well-hover",
        "border-control-hover-line bg-control-hover",
    ),
    (
        "location-well-active",
        "border-accent bg-control-pressed ring-2 ring-accent relief-0 shadow-none",
    ),
    ("location-well-disabled", "opacity-50 relief-0 shadow-none"),
    (
        "floating",
        "rounded-menu bg-raised border border-line shadow-lg",
    ),
    (
        "floating-list",
        "rounded-xl bg-raised border border-line shadow-xl",
    ),
    (
        "prompt",
        "rounded-2xl bg-raised border border-line shadow-xl",
    ),
    (
        "popover",
        "rounded-menu border border-line-faint bg-raised shadow-xl",
    ),
    // Small panels that people can move, such as the one with what a word means. Themes with frames around windows have
    // the same around these, with their title bar.
    (
        "floating-panel",
        "rounded-menu border border-line-faint bg-raised shadow-xl",
    ),
    ("floating-panel-content", ""),
    ("floating-panel-title", ""),
    ("floating-panel-label", "text-fg-muted"),
    ("floating-panel-close", "rounded-full"),
    ("floating-panel-close-hover", "bg-hover"),
    ("floating-panel-close-pressed", "bg-highlight"),
    ("floating-panel-sign", "bg-fg-muted"),
    ("menu-bar", "bg-surface"),
    // What is in the bar of the panel, which its background isn't around
    ("menu-bar-content", ""),
    ("menu-bar-item", "rounded"),
    ("menu-bar-item-active", "bg-control"),
    // The titles of menus in windows, on top of the ones before, and what is after each. Without a theme, there is nothing.
    ("pulldown", ""),
    ("pulldown-active", ""),
    ("pulldown-sign", "hidden"),
    ("menu-bar-label", "text-fg"),
    // The two parts of the panel if it is only in the corner, on top of `menu-bar`
    ("panel-corner", ""),
    // The same at the end of the taskbar, on top of `taskbar`
    ("panel-taskbar", ""),
    (
        "card",
        "rounded-xl shadow-lg bg-raised border border-line inside-fg-normal",
    ),
    (
        "dock",
        "p-1.5 rounded-2xl bg-surface/85 dark:bg-surface/95 contrast-more:bg-surface \
         backdrop-blur-[8px] bubble dark:bubble-200 mirror-150 dark:mirror-200 film-60 \
         dark:film-40 ripple shadow-lg",
    ),
    ("dock-item", ""),
    // Below what runs, and below the active app
    ("dock-dot", ""),
    ("dock-dot-active", ""),
    (
        "taskbar",
        "bg-surface/90 dark:bg-surface/95 contrast-more:bg-surface backdrop-blur-[24px] ring-1 \
         ring-line-faint shadow-lg",
    ),
    ("taskbar-button", "rounded-lg inside-fg-normal"),
    ("taskbar-button-hover", "bg-hover"),
    ("taskbar-button-pressed", "bg-control"),
    ("taskbar-button-attention", "bg-warning/25"),
    ("start-button", "rounded-lg inside-fg-normal"),
    // Minimized windows as icons on the desktop
    ("desktop-icon", "rounded-lg"),
    ("desktop-icon-selected", "bg-black/30"),
    ("desktop-icon-label", "rounded"),
    ("desktop-icon-label-selected", "bg-accent"),
    ("desktop-icon-text", "text-xs text-white text-shadow"),
    ("desktop-icon-text-selected", "text-on-accent"),
    // What someone writes in, if it fills a part of a window
    ("document", ""),
    // Files on the desktop, unless the wallpaper is bright
    ("desktop-name", "text-white text-shadow font-medium"),
    // Behind these names, for each line of them
    ("desktop-name-plate", ""),
    ("start-button-hover", "bg-hover"),
    ("start-button-pressed", "bg-control"),
    (
        "launcher",
        "rounded-[22px] bg-raised/90 dark:bg-raised/97 contrast-more:bg-raised \
         backdrop-blur-[8px] bubble dark:bubble-200 mirror-150 dark:mirror-200 film-60 \
         dark:film-40 ripple shadow-xl",
    ),
    // Around the list of apps
    ("launcher-main", ""),
    // The name of whoever uses this, above two columns, and these
    ("launcher-header", "border-b border-line-faint"),
    ("launcher-pins", ""),
    ("launcher-side", "border-l border-line-faint"),
    ("launcher-item", "h-8 rounded-lg"),
    ("launcher-item-selected", "bg-highlight"),
    (
        "tooltip",
        "rounded-lg bg-raised border border-line shadow-lg",
    ),
    ("list-label", "text-fg"),
    ("list-label-selected", ""),
    ("list-detail-label", "text-fg-muted"),
    ("list-detail-label-selected", ""),
    ("group-box", ""),
    // What a sheet is about, at its top. It isn't needed below a title bar, with `sheet-look=window`.
    ("sheet-title", ""),
    ("source-list", ""),
    // All of the pane of a `navigation-view` that this is in
    ("sidebar", ""),
    // What fills it in most apps, on top of that
    ("sidebar-back", "bg-raised"),
    ("side-item", "rounded-lg"),
    ("side-item-label", "text-fg"),
    ("side-item-selected", "bg-row-selected"),
    // The same if the platform draws the row itself: only what colors the things in it have
    ("side-item-selected-inside", ""),
    ("tab-page", ""),
    ("status-bar", "border-t border-line-faint"),
    ("status-field", ""),
];

/// Of windows, and what is around them
const WINDOWS: &[(&str, &str)] = &[
    ("window", ""),
    ("window-active", ""),
    ("window-content", "bg-surface"),
    // On top of that, the content of a dialog about a window
    ("dialog", ""),
    // Over a window that waits for a dialog in the middle of the screen
    ("window-scrim", "hidden"),
    ("window-content-line", ""),
    ("sheet", ""),
    ("titlebar", "bg-titlebar-inactive border-line"),
    ("titlebar-active", "bg-titlebar border-line"),
    ("titlebar-text", "text-sm text-fg-faint"),
    ("titlebar-text-active", "text-fg"),
    // With `window-signs=flat`: what opens the menu of the window, after the title
    ("titlebar-menu", "rounded-full"),
    (
        "titlebar-menu-sign",
        "w-[7px] h-[7px] border-r-[1.5px] border-b-[1.5px] border-fg-muted rotate-45 -translate-y-px",
    ),
    ("titlebar-menu-sign-active", ""),
    ("window-tray", "bg-control/80 bubble film-60 mirror-160"),
    ("window-dot", "bg-control-hover"),
    ("window-dot-active", "bg-fg-muted"),
    ("window-handle", "bg-fg-muted"),
    ("window-handle-resting", "bg-fg-muted/30"),
    ("overview", "bg-black/40 backdrop-blur-[14px]"),
    (
        "overview-space",
        "rounded-lg border border-white/25 bg-white/10",
    ),
    (
        "overview-space-current",
        "border-2 border-white/90 bg-white/20",
    ),
    ("overview-space-over", "border-2 border-accent bg-accent/40"),
    (
        "overview-new-space",
        "rounded-lg border border-white/40 bg-white/5",
    ),
    ("overview-name", "text-xs text-white/70"),
    ("overview-name-current", "text-white"),
    ("overview-ring", "rounded-xl border-[3px] border-accent"),
    ("overview-close", "rounded-full bg-raised shadow-md"),
    (
        "overview-mini",
        "rounded-[3px] bg-surface border border-line",
    ),
    ("overview-title", "rounded-full bg-raised/90"),
    ("overview-title-text", "text-xs text-fg"),
    (
        "switcher",
        "rounded-[26px] bg-raised/90 dark:bg-raised/97 contrast-more:bg-raised \
         backdrop-blur-[8px] bubble dark:bubble-200 mirror-150 dark:mirror-200 film-60 \
         dark:film-40 ripple shadow-xl",
    ),
    // All are the same, however far a row is from the edge: 26 less the padding.
    ("switcher-item", "rounded-[14px]"),
    ("switcher-item-active", "bg-highlight"),
    ("switcher-text", "text-xs text-fg-muted"),
    ("switcher-text-active", "text-fg"),
    (
        "snap",
        "rounded-window bg-accent/20 border border-accent/60 backdrop-blur-[14px] shadow-xl",
    ),
    (
        "snap-picker",
        "rounded-card bg-raised/90 dark:bg-raised/97 contrast-more:bg-raised bubble shadow-xl",
    ),
    // With few colors, they are as white or black as what they are on.
    (
        "snap-tile",
        "rounded-check bg-control few-colors:border few-colors:border-line-strong",
    ),
    ("snap-tile-other", "bg-accent/25"),
    ("snap-tile-chosen", "bg-accent scale-105"),
    (
        "drag-file",
        "rounded-lg bg-raised border border-line shadow-lg",
    ),
    (
        "shelf",
        "rounded-window bg-raised/90 dark:bg-raised/97 contrast-more:bg-raised backdrop-blur-[14px] \
         border border-line shadow-xl",
    ),
    (
        "shelf-over",
        "bg-raised border-accent ring-2 ring-accent/50",
    ),
    ("shelf-glow", "bg-radial from-accent/30 to-transparent"),
    (
        "shelf-slot",
        "rounded-lg bg-fg/5 few-colors:ring-1 few-colors:ring-line-strong",
    ),
    ("window-frame", "border-4 border-control edge-raised"),
    ("window-button", "bg-control edge-raised"),
    ("window-button-pressed", "edge-pressed"),
    ("window-sign", "bg-fg"),
    ("window-sign-inactive", "bg-fg-muted"),
    ("window-button-hover", ""),
    ("window-button-inactive", ""),
    // The one at the other end of the title bar, and what is in it if it opens the menu
    // What is written on them, in themes with words instead of signs
    ("window-button-word", "text-fg"),
    ("window-button-close-word", ""),
    ("window-button-word-inactive", ""),
    ("window-button-menu", ""),
    ("window-menu-sign", "w-[11px] h-[3px] bg-fg"),
    ("window-menu-sign-inactive", "bg-fg-muted"),
    ("window-sign-on", ""),
    // What is around signs in a strip, and around the strip itself
    ("window-sign-line", "bg-black/60"),
    ("window-sign-line-inactive", "bg-black/40"),
    ("window-strip", "border-line-strong"),
    ("window-strip-inactive", "border-line"),
    ("window-strip-line", "bg-line-strong"),
    ("window-strip-line-inactive", "bg-line"),
    ("window-frame-mark", "bg-fg/30"),
    ("window-frame-mark-level", ""),
    // Those of `beads` each have their own.
    ("window-button-minimize", ""),
    ("window-button-minimize-inactive", ""),
    ("window-button-minimize-hover", ""),
    ("window-button-minimize-pressed", ""),
    ("window-button-maximize", ""),
    ("window-button-maximize-inactive", ""),
    ("window-button-maximize-hover", ""),
    ("window-button-maximize-pressed", ""),
    ("window-button-close", ""),
    ("window-button-close-inactive", ""),
    ("window-button-close-hover", ""),
    ("window-button-close-pressed", ""),
    // Behind a window that fills the screen, where it has no frame
    ("window-frame-filled", "hidden"),
    ("titlebar-title", ""),
    ("titlebar-title-active", ""),
    // Instead of the title bar if that covers the frame, too: what is behind it, the lines along the sides of the
    // whole window, and what is only between these
    ("titlebar-wide", ""),
    ("titlebar-wide-active", ""),
    ("titlebar-wide-sides", ""),
    ("titlebar-wide-sides-active", ""),
    ("titlebar-wide-bar", ""),
    ("titlebar-wide-bar-active", ""),
    // What the title is in if that is higher than the title bar
    ("titlebar-bubble", "px-3 bg-titlebar-inactive"),
    ("titlebar-bubble-active", "bg-titlebar"),
    // The menus of an app in its windows, below the title bar
    ("window-menu-bar", "bg-surface"),
    ("window-frame-active", ""),
    ("window-frame-box", ""),
    ("titlebar-lines", ""),
    ("titlebar-lines-active", ""),
];

static ALL: LazyLock<HashMap<&str, &str>> =
    LazyLock::new(|| WIDGETS.iter().chain(WINDOWS).copied().collect());

/// The classes of a skin without a theme. There are none for one that doesn't exist.
pub fn usual(name: &str) -> &'static str {
    ALL.get(name).copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::props::text::TextProps;
    use crate::props::view::ViewFields;
    use crate::style::tailwind::{apply_classes, apply_text_classes};

    const VARIANTS: [&str; 7] = [
        "light",
        "dark",
        "multicolor",
        "contrast-more",
        "few-colors",
        "no-grays",
        "rtl",
    ];

    /// Whether a view or a text looks different with a class
    fn does_something(class: &str) -> bool {
        let mut view = ViewFields::default();
        apply_classes(&mut view, class);
        let mut text = TextProps::default();
        apply_text_classes(&mut text, class);
        format!("{view:?}") != format!("{:?}", ViewFields::default())
            || format!("{text:?}") != format!("{:?}", TextProps::default())
    }

    #[test]
    fn all_classes_are_known() {
        for (name, classes) in WIDGETS.iter().chain(WINDOWS) {
            for class in classes.split_whitespace() {
                let mut plain = class;
                while let Some((variant, rest)) = plain.split_once(':') {
                    assert!(VARIANTS.contains(&variant), "{name}: {class}");
                    plain = rest;
                }
                assert!(!plain.starts_with("skin-"), "{name}: {class}");
                let is_ink = plain.starts_with(crate::style::ink::CLASS);
                assert!(is_ink || does_something(plain), "{name}: {class}");
            }
        }
        assert!(!does_something("what"));
    }

    #[test]
    fn each_is_there_once() {
        assert_eq!(ALL.len(), WIDGETS.len() + WINDOWS.len());
        assert_eq!(usual("nothing"), "");
        assert!(usual("button").contains("bg-control"));
    }
}
