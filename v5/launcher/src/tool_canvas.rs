// Native tool views: bounded text uses the same label queue and typeface as the launcher.
impl Canvas {
    pub fn tool_text(
        &mut self,
        value: &str,
        bounds: Box4,
        size: i32,
        color: u32,
        bold: bool,
        centered: bool,
    ) {
        if bounds.2 > 0 && bounds.3 > 0 {
            self.labels.push(Label(
                value.to_owned(),
                bounds,
                size,
                color,
                bold,
                centered,
                0,
            ));
        }
    }
}
