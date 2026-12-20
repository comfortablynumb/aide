use aide_text::Rope;
use ropey::iter::Chunks;
use tree_sitter::{Node, TextProvider};

/// Feeds rope chunks to Tree-sitter query predicates without copying.
pub(crate) struct RopeText<'a>(pub &'a Rope);

pub(crate) struct ChunkBytes<'a>(Chunks<'a>);

impl<'a> Iterator for ChunkBytes<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(str::as_bytes)
    }
}

impl<'a> TextProvider<&'a [u8]> for RopeText<'a> {
    type I = ChunkBytes<'a>;

    fn text(&mut self, node: Node) -> Self::I {
        ChunkBytes(self.0.byte_slice(node.start_byte()..node.end_byte()).chunks())
    }
}

/// Returns the rope chunk that starts at `byte`, for the parser callback.
pub(crate) fn chunk_from(rope: &Rope, byte: usize) -> &[u8] {
    if byte >= rope.len_bytes() {
        return &[];
    }

    let (chunk, chunk_start, _, _) = rope.chunk_at_byte(byte);
    &chunk.as_bytes()[byte - chunk_start..]
}
