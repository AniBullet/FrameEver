#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    pub fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> i64 {
        self.x as i64 + self.width as i64
    }

    pub fn bottom(&self) -> i64 {
        self.y as i64 + self.height as i64
    }

    pub fn intersect(&self, other: &Self) -> Option<Self> {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        (right > left as i64 && bottom > top as i64).then(|| {
            Self::new(
                left,
                top,
                (right - left as i64) as u32,
                (bottom - top as i64) as u32,
            )
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpanPiece<D> {
    pub display: D,
    pub source: PixelRect,
    pub dest_x: u32,
    pub dest_y: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpanLayout<D> {
    pub width: u32,
    pub height: u32,
    pub pieces: Vec<SpanPiece<D>>,
}

pub fn span_layout<D>(
    area: PixelRect,
    displays: impl IntoIterator<Item = (D, PixelRect)>,
) -> Option<SpanLayout<D>> {
    let area = PixelRect::new(area.x, area.y, area.width & !1, area.height & !1);
    if area.width == 0 || area.height == 0 {
        return None;
    }
    let pieces: Vec<_> = displays
        .into_iter()
        .filter_map(|(display, bounds)| {
            let overlap = area.intersect(&bounds)?;
            Some(SpanPiece {
                display,
                source: PixelRect::new(
                    overlap.x - bounds.x,
                    overlap.y - bounds.y,
                    overlap.width,
                    overlap.height,
                ),
                dest_x: (overlap.x - area.x) as u32,
                dest_y: (overlap.y - area.y) as u32,
            })
        })
        .collect();
    (pieces.len() >= 2).then_some(SpanLayout {
        width: area.width,
        height: area.height,
        pieces,
    })
}

impl<D> SpanLayout<D> {
    pub fn map_displays<E>(self, mut f: impl FnMut(D) -> E) -> SpanLayout<E> {
        SpanLayout {
            width: self.width,
            height: self.height,
            pieces: self
                .pieces
                .into_iter()
                .map(|piece| SpanPiece {
                    display: f(piece.display),
                    source: piece.source,
                    dest_x: piece.dest_x,
                    dest_y: piece.dest_y,
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side_by_side() -> Vec<(&'static str, PixelRect)> {
        vec![
            ("left", PixelRect::new(0, 0, 1920, 1080)),
            ("right", PixelRect::new(1920, 0, 2560, 1440)),
        ]
    }

    #[test]
    fn an_area_inside_one_display_does_not_span() {
        let area = PixelRect::new(100, 100, 800, 600);
        assert_eq!(span_layout(area, side_by_side()), None);
    }

    #[test]
    fn a_rounding_sliver_on_the_neighbour_does_not_span() {
        let area = PixelRect::new(1120, 100, 801, 600);
        assert_eq!(span_layout(area, side_by_side()), None);
    }

    #[test]
    fn an_even_area_starting_one_pixel_before_a_seam_keeps_both_displays() {
        let area = PixelRect::new(1919, 100, 800, 600);
        let layout = span_layout(area, side_by_side()).unwrap();
        assert_eq!(layout.pieces[0].source, PixelRect::new(1919, 100, 1, 600));
        assert_eq!(layout.pieces[1].source, PixelRect::new(0, 100, 799, 600));
        assert_eq!(layout.pieces[1].dest_x, 1);
    }

    #[test]
    fn an_area_across_the_edge_is_cut_into_display_relative_pieces() {
        let area = PixelRect::new(1520, 200, 800, 400);
        let layout = span_layout(area, side_by_side()).unwrap();
        assert_eq!((layout.width, layout.height), (800, 400));
        assert_eq!(
            layout.pieces,
            vec![
                SpanPiece {
                    display: "left",
                    source: PixelRect::new(1520, 200, 400, 400),
                    dest_x: 0,
                    dest_y: 0,
                },
                SpanPiece {
                    display: "right",
                    source: PixelRect::new(0, 200, 400, 400),
                    dest_x: 400,
                    dest_y: 0,
                },
            ]
        );
    }

    #[test]
    fn displays_at_negative_desktop_positions_and_gaps_leave_uncovered_parts_out() {
        let displays = vec![
            ("main", PixelRect::new(0, 0, 1920, 1080)),
            ("above-left", PixelRect::new(-1280, -1024, 1280, 1024)),
        ];
        let area = PixelRect::new(-200, -300, 600, 601);
        let layout = span_layout(area, displays).unwrap();
        assert_eq!((layout.width, layout.height), (600, 600));
        assert_eq!(
            layout.pieces,
            vec![
                SpanPiece {
                    display: "main",
                    source: PixelRect::new(0, 0, 400, 300),
                    dest_x: 200,
                    dest_y: 300,
                },
                SpanPiece {
                    display: "above-left",
                    source: PixelRect::new(1080, 724, 200, 300),
                    dest_x: 0,
                    dest_y: 0,
                },
            ]
        );
    }
}
