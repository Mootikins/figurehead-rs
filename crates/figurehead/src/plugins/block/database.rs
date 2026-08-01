//! Block diagram database
//!
//! Arena-based storage for the block hierarchy plus the edge list, mirroring
//! mermaid's `blockDB`. Blocks form a tree (composites own children); edges
//! reference blocks by id and are rendered as overlays.

use std::collections::HashMap;

/// Shape of a block, matching mermaid's `typeStr2Type` vocabulary
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockShape {
    /// `[]` — plain rectangle
    Square,
    /// `()` — rounded rectangle
    Round,
    /// `([])` — stadium / pill
    Stadium,
    /// `[[]]` — subroutine (double vertical walls)
    Subroutine,
    /// `[()]` — cylinder / database
    Cylinder,
    /// `(())` — circle
    Circle,
    /// `((()))` — double circle
    DoubleCircle,
    /// `>]` — asymmetric flag
    Asymmetric,
    /// `{}` — rhombus / decision
    Diamond,
    /// `{{}}` — hexagon
    Hexagon,
    /// `[/ /]` — parallelogram leaning right
    LeanRight,
    /// `[\ \]` — parallelogram leaning left
    LeanLeft,
    /// `[/ \]` — trapezoid (narrow top)
    Trapezoid,
    /// `[\ /]` — inverted trapezoid (wide top)
    InvTrapezoid,
    /// `<["label"]>(dir, ...)` — fat block arrow
    BlockArrow(Vec<ArrowDir>),
    /// `space` — invisible filler cell
    Space,
    /// `block ... end` — nested grid container
    Composite,
}

/// Direction(s) of a block arrow
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrowDir {
    Right,
    Left,
    Up,
    Down,
    /// Both left and right
    X,
    /// Both up and down
    Y,
}

impl ArrowDir {
    /// Parse a direction keyword
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "right" => Some(Self::Right),
            "left" => Some(Self::Left),
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            "x" => Some(Self::X),
            "y" => Some(Self::Y),
            _ => None,
        }
    }
}

/// Arrowhead style at the end of an edge
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrowHead {
    /// `---` — open line, no head
    None,
    /// `-->` — pointed head
    Point,
    /// `--x` — cross head
    Cross,
    /// `--o` — circle head
    Circle,
}

/// A single block in the diagram
#[derive(Debug, Clone)]
pub struct Block {
    /// Identifier (unique; synthetic for spaces and anonymous composites)
    pub id: String,
    /// Display label (defaults to the id for leaf blocks)
    pub label: String,
    /// Shape variant
    pub shape: BlockShape,
    /// How many grid columns this block spans
    pub width_in_columns: usize,
    /// Column count for composites (`None` = auto: single row)
    pub columns: Option<usize>,
    /// Child block indices (composites only)
    pub children: Vec<usize>,
}

impl Block {
    /// Create a new leaf block
    pub fn leaf(id: impl Into<String>, shape: BlockShape) -> Self {
        let id = id.into();
        Self {
            label: id.clone(),
            id,
            shape,
            width_in_columns: 1,
            columns: None,
            children: Vec::new(),
        }
    }

    /// Create a new composite block
    pub fn composite(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: String::new(),
            shape: BlockShape::Composite,
            width_in_columns: 1,
            columns: None,
            children: Vec::new(),
        }
    }
}

/// An edge between two blocks
#[derive(Debug, Clone)]
pub struct BlockEdge {
    /// Source block id
    pub from: String,
    /// Target block id
    pub to: String,
    /// Optional edge label
    pub label: Option<String>,
    /// Arrowhead at the target end
    pub head: ArrowHead,
}

/// Parsed block diagram: block arena plus edges
#[derive(Debug, Clone, Default)]
pub struct BlockDiagram {
    /// All blocks; index 0 is the invisible root composite
    pub blocks: Vec<Block>,
    /// Lookup from user-visible id to arena index
    pub ids: HashMap<String, usize>,
    /// Edges between blocks
    pub edges: Vec<BlockEdge>,
}

impl BlockDiagram {
    /// Create a diagram containing only the root composite
    pub fn new() -> Self {
        let root = Block::composite("__root__");
        Self {
            blocks: vec![root],
            ids: HashMap::new(),
            edges: Vec::new(),
        }
    }

    /// Index of the root composite
    pub fn root(&self) -> usize {
        0
    }

    /// Look up a block index by id
    pub fn lookup(&self, id: &str) -> Option<usize> {
        self.ids.get(id).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_diagram_has_root() {
        let d = BlockDiagram::new();
        assert_eq!(d.blocks.len(), 1);
        assert_eq!(d.blocks[d.root()].shape, BlockShape::Composite);
    }

    #[test]
    fn arrow_dir_parse() {
        assert_eq!(ArrowDir::parse("right"), Some(ArrowDir::Right));
        assert_eq!(ArrowDir::parse("y"), Some(ArrowDir::Y));
        assert_eq!(ArrowDir::parse("bogus"), None);
    }
}
