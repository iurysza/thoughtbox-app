//! Shared anchored-menu positioning and navigation (quiet-md design/menu pattern).

use gpui::*;

pub(crate) fn step(
    enabled: impl IntoIterator<Item = bool>,
    at: usize,
    forward: bool,
) -> Option<usize> {
    let stops: Vec<_> = enabled
        .into_iter()
        .enumerate()
        .filter_map(|(i, ok)| ok.then_some(i))
        .collect();
    super::focus::pick(&stops, Some(&at), forward).map(|i| stops[i])
}

pub(crate) fn at_pointer(
    at: Point<Pixels>,
    size: Size<Pixels>,
    viewport: Size<Pixels>,
) -> Point<Pixels> {
    let margin = px(8.0);
    let axis = |at: Pixels, size: Pixels, limit: Pixels| {
        let edge = (limit - size - margin).max(margin);
        (if at > edge { at - size } else { at }).clamp(margin, edge)
    };
    point(
        axis(at.x, size.width, viewport.width),
        axis(at.y, size.height, viewport.height),
    )
}
