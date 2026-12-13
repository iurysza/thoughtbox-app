use gpui::{prelude::*, *};

use super::Section;

pub(super) fn tile(section: Section) -> Div {
    let tint = rgb(match section {
        Section::General => 0x98989e,
        Section::Appearance => 0x0096ff,
        Section::Ai => 0xd329e9,
        Section::Shortcuts => 0xff922c,
    });
    let white = rgb(0xffffff);
    div()
        .size(px(20.))
        .flex_none()
        .rounded(px(5.5))
        .bg(tint)
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let coord = |x, y| bounds.origin + point(px(x), px(y));
                    let stamp = |window: &mut Window, x, y, width, height, radius, color| {
                        window.paint_quad(
                            fill(Bounds::new(coord(x, y), size(px(width), px(height))), color)
                                .corner_radii(px(radius)),
                        );
                    };
                    let polygon = |window: &mut Window, vertices: &[(f32, f32)]| {
                        let mut path = PathBuilder::fill();
                        let Some((&(x, y), rest)) = vertices.split_first() else {
                            return;
                        };
                        path.move_to(coord(x, y));
                        for &(x, y) in rest {
                            path.line_to(coord(x, y));
                        }
                        path.close();
                        match path.build() {
                            Ok(path) => window.paint_path(path, white),
                            Err(err) => {
                                eprintln!("thoughtbox: could not draw Settings icon: {err}")
                            }
                        }
                    };
                    let sparkle = |window: &mut Window, x: f32, y: f32, r: f32| {
                        let n = r * 0.26;
                        polygon(
                            window,
                            &[
                                (x, y - r),
                                (x + n, y - n),
                                (x + r, y),
                                (x + n, y + n),
                                (x, y + r),
                                (x - n, y + n),
                                (x - r, y),
                                (x - n, y - n),
                            ],
                        );
                    };
                    match section {
                        Section::General => {
                            let vertices = (0..32)
                                .map(|k| {
                                    let radius = if k % 4 < 2 { 5.8 } else { 4.5 };
                                    let angle = k as f32 * std::f32::consts::TAU / 32.;
                                    (10. + radius * angle.cos(), 10. + radius * angle.sin())
                                })
                                .collect::<Vec<_>>();
                            polygon(window, &vertices);
                            stamp(window, 8.3, 8.3, 3.4, 3.4, 2., tint);
                        }
                        Section::Appearance => {
                            polygon(
                                window,
                                &[
                                    (7.2, 5.1),
                                    (8.2, 3.8),
                                    (9.6, 4.1),
                                    (15.6, 9.8),
                                    (15.9, 11.3),
                                    (14.6, 12.7),
                                    (13.2, 12.5),
                                    (10.9, 10.3),
                                    (9.8, 11.6),
                                    (8.1, 10.1),
                                    (9.2, 8.7),
                                    (7.2, 6.8),
                                ],
                            );
                            polygon(
                                window,
                                &[
                                    (7.5, 10.7),
                                    (9.4, 12.4),
                                    (8.6, 14.4),
                                    (6.4, 15.3),
                                    (4.1, 15.7),
                                    (5.4, 13.8),
                                    (5.8, 12.2),
                                ],
                            );
                        }
                        Section::Ai => {
                            sparkle(window, 10.3, 11., 4.7);
                            sparkle(window, 5.7, 5.8, 2.4);
                        }
                        Section::Shortcuts => {
                            stamp(window, 3.8, 5.8, 12.4, 8.4, 1.4, white);
                            for row in 0..2 {
                                for col in 0..5 {
                                    stamp(
                                        window,
                                        5. + col as f32 * 2.05,
                                        7. + row as f32 * 1.9,
                                        1.15,
                                        1.1,
                                        0.28,
                                        tint,
                                    );
                                }
                            }
                            stamp(window, 7.3, 11.25, 5.4, 1.3, 0.3, tint);
                        }
                    }
                },
            )
            .size_full(),
        )
}
