//! A table of a body.

use super::{Builder, Cell, Face, Kind, Node, Text, html};

impl Builder {
    pub(super) fn table(&mut self, rows: &[Vec<html::Cell>]) -> Node {
        let join = std::mem::replace(&mut self.join, " ");
        let mut out = Vec::with_capacity(rows.len());
        for (row_index, row) in rows.iter().enumerate() {
            let mut cells = Vec::with_capacity(row.len());
            for (column, cell) in row.iter().enumerate() {
                self.next = Some(match (row_index, column) {
                    (0, 0) => join,
                    (_, 0) => "\n",
                    _ => "\t",
                });
                let from = self.body.texts.len();
                let mut content = self.blocks(&cell.content);
                if from == self.body.texts.len() {
                    // An empty cell keeps its column in a copy.
                    let index = self.push(Text::default());
                    content.push(Node::Text(index, Kind::Paragraph, None));
                }
                if cell.header {
                    for text in &mut self.body.texts[from..] {
                        let all = 0..text.text.len();
                        text.faces.iter_mut().for_each(|(_, face)| face.bold = true);
                        if text.faces.is_empty() && !all.is_empty() {
                            text.faces.push((
                                all,
                                Face {
                                    bold: true,
                                    ..Face::default()
                                },
                            ));
                        }
                    }
                }
                cells.push(Cell {
                    header: cell.header,
                    align: cell.align,
                    content,
                });
            }
            out.push(cells);
        }
        self.join = join;
        Node::Table { rows: out }
    }
}
