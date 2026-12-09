//! Interactive UI node definitions produced by Ahsare `view` / `ekran` blocks.

/// Rendered UI element produced by [`crate::AhsareInterpreter::render_ui`].
#[derive(Clone, PartialEq, Debug)]
pub enum UiNode {
    /// Prominent heading text (`Title(...)`).
    Title(String),
    /// Standard body text (`Text(...)`).
    Text(String),
    /// Compact status badge (`Badge(...)`).
    Badge(String),
    /// Interactive button bound to a zero-based action index (`Button(label, action)`).
    Button {
        /// Action identifier passed to [`crate::AhsareInterpreter::dispatch_ui_action`].
        id: usize,
        /// Button label text.
        label: String,
    },
    /// Interactive integer slider bound to a live variable (`Slider(label, var, min..max)`).
    Slider {
        /// Name of the bound state variable.
        var_name: String,
        /// Slider label text.
        label: String,
        /// Current integer value of `var_name`.
        current: i64,
        /// Minimum allowed slider value.
        min: i64,
        /// Maximum allowed slider value.
        max: i64,
    },
    /// Progress bar displaying `value / max` (`Progress(label, expr, max_expr)`).
    Progress {
        /// Progress bar label text.
        label: String,
        /// Current progress value.
        value: f64,
        /// Maximum progress value.
        max: f64,
    },
    /// Layout container (`Card`, `VStack`, `HStack`) wrapping child UI nodes.
    Container {
        /// Container kind name (e.g. `"Card"`, `"VStack"`, `"HStack"`).
        kind: String,
        /// Child UI nodes inside this container.
        children: Vec<UiNode>,
    },
}
