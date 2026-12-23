use crate::format::count;
use crate::{Id, Index};

/// A place on the map, in the units the map was asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone)]
pub struct Tile {
    /// `None` for the tile that stands for everything too small to draw.
    pub id: Option<Id>,
    pub name: String,
    pub bytes: u64,
    pub folder: bool,
    pub rect: Rect,
}

/// The least area of a tile, enough for a finger and a short name.
const LEAST_AREA: f32 = 44.0 * 44.0;

impl Index {
    /// What is in the folder `id`, or in the whole Drive, as a treemap: every
    /// tile's area is its part of the bytes. Largest first. Empty items have no
    /// tile.
    pub fn map(&self, id: Option<&str>, width: f32, height: f32) -> Vec<Tile> {
        let area = width * height;
        if !(width > 0.0 && height > 0.0 && area.is_finite()) {
            return Vec::new();
        }
        let mut tiles: Vec<Tile> = match id {
            Some(id) => self
                .children(id)
                .map(|entry| Tile {
                    id: Some(entry.id.clone()),
                    name: entry.name.clone(),
                    bytes: self.total(&entry.id).bytes,
                    folder: entry.is_folder(),
                    rect: Rect::default(),
                })
                .collect(),
            None => self
                .root_uses()
                .into_iter()
                .map(|root| Tile {
                    id: Some(root.id),
                    name: root.name,
                    bytes: root.total.bytes,
                    folder: true,
                    rect: Rect::default(),
                })
                .collect(),
        };
        tiles.retain(|tile| tile.bytes > 0);
        tiles.sort_by(|a, b| (b.bytes, &a.name).cmp(&(a.bytes, &b.name)));
        let whole: u64 = tiles.iter().map(|tile| tile.bytes).sum();
        if whole == 0 {
            return tiles;
        }

        let scale = f64::from(area) / whole as f64;
        let small = tiles.partition_point(|tile| (tile.bytes as f64 * scale) as f32 >= LEAST_AREA);
        // A single small one keeps its own name.
        if tiles.len() - small > 1 {
            let rest = tiles.split_off(small);
            tiles.push(Tile {
                id: None,
                name: count(rest.len() as u64, "smaller item", "smaller items"),
                bytes: rest.iter().map(|tile| tile.bytes).sum(),
                folder: false,
                rect: Rect::default(),
            });
        }

        let areas: Vec<f32> = tiles
            .iter()
            .map(|tile| (tile.bytes as f64 * scale) as f32)
            .collect();
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
        for (tile, rect) in tiles.iter_mut().zip(squarify(&areas, whole)) {
            tile.rect = rect;
        }
        tiles
    }
}

/// Rows along the shorter side, each filled while that makes its tiles
/// squarer (Bruls, Huizing and van Wijk, "Squarified Treemaps").
fn squarify(areas: &[f32], mut free: Rect) -> Vec<Rect> {
    let mut placed = Vec::with_capacity(areas.len());
    let mut rest = areas;
    while !rest.is_empty() {
        let side = free.width.min(free.height).max(f32::MIN_POSITIVE);
        let mut row = 1;
        while row < rest.len() && worst(&rest[..=row], side) <= worst(&rest[..row], side) {
            row += 1;
        }
        let (now, later) = rest.split_at(row);
        let sum: f32 = now.iter().sum();
        let upright = free.width >= free.height;
        // The last row takes what rounding left over.
        let depth = if later.is_empty() {
            free.width.max(free.height)
        } else {
            sum / side
        };
        let mut at = 0.0;
        for area in now {
            let length = side * area / sum;
            placed.push(if upright {
                Rect {
                    x: free.x,
                    y: free.y + at,
                    width: depth,
                    height: length,
                }
            } else {
                Rect {
                    x: free.x + at,
                    y: free.y,
                    width: length,
                    height: depth,
                }
            });
            at += length;
        }
        if upright {
            free.x += depth;
            free.width = (free.width - depth).max(0.0);
        } else {
            free.y += depth;
            free.height = (free.height - depth).max(0.0);
        }
        rest = later;
    }
    placed
}

/// The worst ratio of a row's tiles, 1 being a square.
fn worst(row: &[f32], side: f32) -> f32 {
    let sum: f32 = row.iter().sum();
    let depth = sum / side;
    row.iter()
        .map(|area| {
            let length = area / depth;
            (length / depth).max(depth / length)
        })
        .fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RootKind;
    use crate::index::tests::{file, folder, root};

    fn index(sizes: &[u64]) -> Index {
        let mut index = Index::default();
        index.add_root(root("top", RootKind::MyFiles), folder("top", None));
        for (n, size) in sizes.iter().enumerate() {
            index.insert(file(&format!("f{n:04}"), "top", *size));
        }
        index
    }

    #[test]
    fn tiles_fill_the_map_by_size_without_overlap() {
        let index = index(&[600, 600, 400, 300, 200, 200, 100, 0]);
        let tiles = index.map(Some("top"), 600.0, 400.0);
        assert_eq!(tiles.len(), 7);
        let area = |r: Rect| r.width * r.height;
        for tile in &tiles {
            let expected = tile.bytes as f32 / 2400.0 * 240_000.0;
            assert!((area(tile.rect) - expected).abs() < 5.0);
            let r = tile.rect;
            assert!(r.x >= -0.1 && r.y >= -0.1);
            assert!(r.x + r.width <= 600.1 && r.y + r.height <= 400.1);
            assert!((r.width / r.height).max(r.height / r.width) < 4.0);
        }
        for (n, a) in tiles.iter().enumerate() {
            for b in &tiles[n + 1..] {
                let (a, b) = (a.rect, b.rect);
                let wide = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
                let high = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
                assert!(wide < 0.1 || high < 0.1);
            }
        }
    }

    #[test]
    fn crumbs_share_one_tile() {
        let mut sizes = vec![1_000_000];
        sizes.extend([1; 500]);
        let tiles = index(&sizes).map(Some("top"), 300.0, 300.0);
        assert_eq!(tiles.len(), 2);
        assert!(tiles[1].id.is_none());
        assert_eq!(tiles[1].name, "500 smaller items");
        assert_eq!(tiles[1].bytes, 500);
    }

    #[test]
    fn nothing_to_show_is_no_tile() {
        assert!(index(&[]).map(None, 100.0, 100.0).is_empty());
        assert!(index(&[5]).map(None, 0.0, 100.0).is_empty());
        assert_eq!(index(&[5]).map(None, 100.0, 100.0)[0].name, "My files");
    }
}
