//! Flexbox layout with `taffy`. Boxes are looked up by name after solving.

use crate::canvas::Rect;
use std::collections::HashMap;
use taffy::prelude::*;

/// Sizes are in canvas units.
#[derive(Clone, Default)]
pub struct Flex {
    style: Style,
    key: Option<String>,
    children: Vec<Flex>,
}

impl Flex {
    pub fn row() -> Self {
        Self {
            style: Style { flex_direction: FlexDirection::Row, flex_shrink: 0.0, ..Default::default() },
            ..Default::default()
        }
    }
    pub fn column() -> Self {
        Self {
            style: Style { flex_direction: FlexDirection::Column, flex_shrink: 0.0, ..Default::default() },
            ..Default::default()
        }
    }
    pub fn item(key: impl Into<String>, w: f32, h: f32) -> Self {
        Self::row().size(w, h).key(key)
    }
    pub fn spacer() -> Self {
        Self::row().grow(1.0)
    }
    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }
    pub fn size(self, w: f32, h: f32) -> Self {
        self.width(w).height(h)
    }
    pub fn width(mut self, w: f32) -> Self {
        self.style.size.width = length(w);
        self
    }
    pub fn height(mut self, h: f32) -> Self {
        self.style.size.height = length(h);
        self
    }
    pub fn grow(mut self, g: f32) -> Self {
        self.style.flex_grow = g;
        self
    }
    pub fn gap(mut self, g: f32) -> Self {
        self.style.gap = Size { width: length(g), height: length(g) };
        self
    }
    pub fn pad(mut self, x: f32, y: f32) -> Self {
        self.style.padding = taffy::Rect { left: length(x), right: length(x), top: length(y), bottom: length(y) };
        self
    }
    /// Centers children on the cross axis.
    pub fn center(mut self) -> Self {
        self.style.align_items = AlignItems::CENTER;
        self
    }
    /// Centers children on the main axis.
    pub fn middle(mut self) -> Self {
        self.style.justify_content = JustifyContent::CENTER;
        self
    }
    pub fn child(mut self, c: Flex) -> Self {
        self.children.push(c);
        self
    }
    pub fn children(mut self, c: impl IntoIterator<Item = Flex>) -> Self {
        self.children.extend(c);
        self
    }

    fn build(self, tree: &mut TaffyTree<()>, keys: &mut Vec<(String, NodeId)>) -> NodeId {
        let children: Vec<_> = self.children.into_iter().map(|c| c.build(tree, keys)).collect();
        // Only fails for node ids from another tree.
        let id = tree.new_with_children(self.style, &children).expect("layout node");
        if let Some(k) = self.key {
            keys.push((k, id));
        }
        id
    }

    /// Lays out the tree, stretching the root to `bounds`.
    pub fn solve(mut self, bounds: Rect) -> Layout {
        self.style.size = Size { width: length(bounds.w), height: length(bounds.h) };
        let (mut tree, mut keys) = (TaffyTree::new(), vec![]);
        tree.disable_rounding();
        let root = self.build(&mut tree, &mut keys);
        tree.compute_layout(root, Size::MAX_CONTENT).expect("layout");
        let rects = keys
            .into_iter()
            .map(|(key, mut id)| {
                let l = tree.layout(id).expect("layout node");
                let mut r = Rect::new(l.location.x, l.location.y, l.size.width, l.size.height);
                while let Some(p) = tree.parent(id) {
                    let l = tree.layout(p).expect("layout node");
                    (r.x, r.y, id) = (r.x + l.location.x, r.y + l.location.y, p);
                }
                (key, Rect { x: r.x + bounds.x, y: r.y + bounds.y, ..r })
            })
            .collect();
        Layout { rects }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    rects: HashMap<String, Rect>,
}

impl Layout {
    /// Panics on an unknown name in debug builds, returns an empty rectangle in release.
    pub fn get(&self, key: &str) -> Rect {
        debug_assert!(self.rects.contains_key(key), "no layout box named {key}");
        self.rects.get(key).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_layout_gives_absolute_rects() {
        let l = Flex::column()
            .pad(10.0, 20.0)
            .gap(5.0)
            .child(Flex::item("title", 100.0, 30.0))
            .child(Flex::row().grow(1.0).child(Flex::spacer().key("left")).child(Flex::item("right", 50.0, 40.0)))
            .solve(Rect::new(100.0, 200.0, 400.0, 300.0));
        assert_eq!(l.get("title"), Rect::new(110.0, 220.0, 100.0, 30.0));
        assert_eq!(l.get("right"), Rect::new(440.0, 255.0, 50.0, 40.0));
        assert_eq!(l.get("left").w, 330.0);
    }
}
