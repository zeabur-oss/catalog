//! Every Helm value a component sets says why: a comment on the value, its key or a block that
//! holds it. Inside a nested block, a comment above its first entry covers the block; at the top
//! of the values each key needs its own.

use granit_parser::{Event, Marker, Parser, Placement, StructureStyle};
use zeabur_catalog_format::problem::FieldPath;

/// A node of the values, with whether a comment explains it.
#[derive(Debug)]
struct Node {
    /// A comment on the line above it.
    above: bool,
    /// A comment after it on its line.
    right: bool,
    kind: Kind,
}

#[derive(Debug)]
enum Kind {
    Scalar(String),
    Map(Vec<(usize, usize)>),
    Seq(Vec<usize>),
}

impl Node {
    const fn commented(&self) -> bool {
        self.above || self.right
    }
}

/// A step of the path to a node of a YAML file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step<'a> {
    /// The value of a key of a mapping.
    Key(&'a str),
    /// An item of a list.
    Index(usize),
}

/// The node at `path` of the YAML `text`, with its comments, as a document of its own: what
/// follows the key on its line and the lines of the node, less their common indentation. `None`
/// when the file has no such node.
///
/// # Errors
///
/// `text` is not YAML.
pub(crate) fn node_text(text: &str, path: &[Step<'_>]) -> Result<Option<String>, String> {
    let Some((key_end, end)) = node_span(text, path)? else {
        return Ok(None);
    };
    let rest = text.get(key_end..end).unwrap_or_default();
    let rest = rest.strip_prefix(':').unwrap_or(rest);
    let (line, lines) = rest.split_once('\n').unwrap_or((rest, ""));
    let line = line.trim();
    if !line.is_empty() && !line.starts_with('#') {
        // A flow collection on the key's line.
        return Ok(Some(rest.trim().to_owned()));
    }
    let indent = lines
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    // A comment on the key's line is left out: it explains no value.
    let mut out = String::new();
    for l in lines.lines() {
        out.push_str(l.get(indent..).unwrap_or_else(|| l.trim_start()));
        out.push('\n');
    }
    Ok(Some(out))
}

/// Where the key of the node at `path` ends and where the line of the node's last value ends, as
/// byte offsets.
fn node_span(text: &str, path: &[Step<'_>]) -> Result<Option<(usize, usize)>, String> {
    let mut open: Vec<Open> = Vec::new();
    // The depth and key end of the collection found, once found.
    let mut found: Option<(usize, usize)> = None;
    // Where the last value read ends: a block collection's end event spans up to the next token.
    let mut last = 0;
    // The end of the node's last value, with the rest of its line when that holds only a comment.
    // Inside a flow collection the rest of the line can be the parent's closing delimiters.
    let line_end = |at: usize| {
        let end = text
            .get(at..)
            .and_then(|t| t.find('\n'))
            .map_or(text.len(), |n| at + n);
        let rest = text.get(at..end).unwrap_or_default().trim();
        if rest.is_empty() || rest.starts_with('#') {
            end
        } else {
            at
        }
    };
    for next in Parser::new_from_str(text) {
        let (event, span) = next.map_err(|e| e.to_string())?;
        #[expect(
            clippy::wildcard_enum_match_arm,
            reason = "granit-parser's Event is non-exhaustive"
        )]
        let start = match event {
            Event::MappingStart { style, .. } => Some((true, style == StructureStyle::Flow)),
            Event::SequenceStart { style, .. } => Some((false, style == StructureStyle::Flow)),
            Event::Scalar { .. } | Event::Alias { .. } | Event::UnresolvedAlias { .. } => None,
            Event::MappingEnd { .. } | Event::SequenceEnd { .. } => {
                if open.pop().is_some_and(|o| o.flow) {
                    last = byte(text, &span.end);
                }
                if let Some((depth, key_end)) = found
                    && open.len() == depth
                {
                    return Ok(Some((key_end, line_end(last))));
                }
                finish(&mut open);
                continue;
            }
            _ => continue,
        };
        // A scalar read as a mapping key.
        if start.is_none()
            && let Some(o) = open.last_mut()
            && o.map
            && o.key.is_none()
        {
            if let Event::Scalar { value, .. } = &event {
                o.key = Some((value.to_string(), byte(text, &span.end)));
            }
            continue;
        }
        let here = node_key(&open, path);
        if let Some((map, flow)) = start {
            if found.is_none()
                && let Some(key_end) = here
            {
                found = Some((open.len(), key_end));
            }
            open.push(Open {
                map,
                flow,
                key: None,
                items: 0,
            });
        } else {
            last = byte(text, &span.end);
            if let Some(key_end) = here {
                return Ok(Some((key_end, line_end(last))));
            }
            finish(&mut open);
        }
    }
    Ok(None)
}

/// Where the key ends of the node that `open` is about to read, when that node is at `path`.
fn node_key(open: &[Open], path: &[Step<'_>]) -> Option<usize> {
    if open.len() != path.len() {
        return None;
    }
    let mut key_end = None;
    for (o, step) in open.iter().zip(path) {
        match (step, o.map, &o.key) {
            (Step::Key(want), true, Some((key, end))) if key == want => key_end = Some(*end),
            (Step::Index(want), false, _) if o.items == *want => {}
            _ => return None,
        }
    }
    key_end
}

/// The byte offset of `at` in `text`.
fn byte(text: &str, at: &Marker) -> usize {
    at.byte_offset().unwrap_or_else(|| {
        text.char_indices()
            .nth(at.index())
            .map_or(text.len(), |(b, _)| b)
    })
}

/// A collection open while [`node_span`] reads a file.
#[derive(Debug)]
struct Open {
    /// A mapping, or else a list.
    map: bool,
    /// Written in flow style, between brackets or braces.
    flow: bool,
    /// In a mapping, the key read for its next value, with where the key ends.
    key: Option<(String, usize)>,
    /// In a list, the count of items read.
    items: usize,
}

/// Moves the innermost open collection past the node just read.
fn finish(open: &mut [Open]) {
    if let Some(o) = open.last_mut() {
        if o.map {
            o.key = None;
        } else {
            o.items += 1;
        }
    }
}

/// The paths of the values in `values` that no comment explains, such as `controller.replicas`
/// or `args[0]`.
///
/// # Errors
///
/// `values` is not YAML.
pub(crate) fn unexplained(values: &str) -> Result<Vec<FieldPath>, String> {
    let tree = Tree::parse(values)?;
    let mut out = Vec::new();
    if let Some(root) = tree.root {
        tree.walk(root, &FieldPath::root(), tree.document, &mut out);
    }
    Ok(out)
}

#[derive(Debug, Default)]
struct Tree {
    nodes: Vec<Node>,
    root: Option<usize>,
    /// A comment above the values, apart from the first key, covers all of them.
    document: bool,
}

impl Tree {
    fn parse(text: &str) -> Result<Self, String> {
        let mut tree = Self::default();
        // Each open block, with the key read for its next entry.
        let mut open: Vec<(usize, Option<usize>)> = Vec::new();
        let mut above = false;
        let mut last: Option<usize> = None;
        for next in Parser::new_from_str(text) {
            let (event, _) = next.map_err(|e| e.to_string())?;
            #[expect(
                clippy::wildcard_enum_match_arm,
                reason = "granit-parser's Event and Placement are non-exhaustive"
            )]
            let (kind, flow) = match event {
                // An empty comment explains nothing.
                Event::Comment { value, .. } if value.trim().is_empty() => continue,
                Event::Comment {
                    placement: Placement::Above,
                    ..
                } => {
                    above = true;
                    continue;
                }
                Event::Comment {
                    placement: Placement::Right,
                    ..
                } => {
                    if let Some(node) = last.and_then(|i| tree.nodes.get_mut(i)) {
                        node.right = true;
                    }
                    continue;
                }
                Event::Comment {
                    placement: Placement::Free | Placement::Last,
                    ..
                } => {
                    tree.document |= tree.root.is_none();
                    continue;
                }
                Event::MappingEnd { .. } | Event::SequenceEnd { .. } => {
                    last = open.pop().map(|(block, _)| block);
                    continue;
                }
                Event::Scalar { value, .. } => (Kind::Scalar(value.into_owned()), false),
                Event::Alias { .. } | Event::UnresolvedAlias { .. } => {
                    (Kind::Scalar(String::new()), false)
                }
                Event::MappingStart { style, .. } => {
                    (Kind::Map(Vec::new()), style == StructureStyle::Flow)
                }
                Event::SequenceStart { style, .. } => {
                    (Kind::Seq(Vec::new()), style == StructureStyle::Flow)
                }
                // Stream and document bounds, anchors, and events of later versions: no node.
                _ => continue,
            };
            let block = matches!(kind, Kind::Map(_) | Kind::Seq(_));
            let index = tree.nodes.len();
            // A comment above a nested block explains the block. Above the top block it belongs to
            // the first key, which needs its own as every top key does.
            tree.nodes.push(Node {
                above: !(block && open.is_empty()) && std::mem::take(&mut above),
                right: false,
                kind,
            });
            tree.attach(&mut open, index);
            if block {
                open.push((index, None));
                // A comment after `[` or `{` on its line explains a flow collection.
                last = flow.then_some(index);
            } else {
                last = Some(index);
            }
        }
        Ok(tree)
    }

    fn attach(&mut self, open: &mut [(usize, Option<usize>)], index: usize) {
        let Some((block, key)) = open.last_mut() else {
            self.root.get_or_insert(index);
            return;
        };
        match self.nodes.get_mut(*block).map(|n| &mut n.kind) {
            Some(Kind::Map(entries)) => match key.take() {
                Some(k) => entries.push((k, index)),
                None => *key = Some(index),
            },
            Some(Kind::Seq(items)) => items.push(index),
            Some(Kind::Scalar(_)) | None => {}
        }
    }

    fn walk(&self, index: usize, path: &FieldPath, explained: bool, out: &mut Vec<FieldPath>) {
        let Some(node) = self.nodes.get(index) else {
            return;
        };
        let explained =
            explained || node.commented() || (!path.is_empty() && self.first_above(node));
        match &node.kind {
            Kind::Map(entries) => {
                for &(key, value) in entries {
                    let key = self.nodes.get(key);
                    let name = match key.map(|k| &k.kind) {
                        Some(Kind::Scalar(name)) => name.as_str(),
                        _ => "",
                    };
                    let by_key = key.is_some_and(Node::commented);
                    self.walk(value, &path.clone().key(name), explained || by_key, out);
                }
            }
            Kind::Seq(items) => {
                for (i, &item) in items.iter().enumerate() {
                    self.walk(item, &path.clone().index(i), explained, out);
                }
            }
            Kind::Scalar(_) => {
                if !explained {
                    out.push(path.clone());
                }
            }
        }
    }

    /// Whether the first entry of a block, or the first key of its first entry, has a comment
    /// above it.
    fn first_above(&self, node: &Node) -> bool {
        let first = match &node.kind {
            Kind::Map(entries) => entries.first().map(|&(key, _)| key),
            Kind::Seq(items) => items.first().copied(),
            Kind::Scalar(_) => None,
        };
        let Some(first) = first.and_then(|i| self.nodes.get(i)) else {
            return false;
        };
        first.above
            || matches!(&first.kind, Kind::Map(entries)
                if entries.first().and_then(|&(k, _)| self.nodes.get(k)).is_some_and(|k| k.above))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_values_no_comment_explains() {
        let cases: &[(&str, &[&str])] = &[
            ("", &[]),
            ("a: 1\n", &["a"]),
            ("a: 1 # why\n", &[]),
            ("# why\na: 1\nb: 2\n", &["b"]),
            ("# all of them\n\na: 1\nb: 2\n", &[]),
            ("a: # why\n  b: 1\n  c: 2\n", &[]),
            ("a:\n  # the block\n  b: 1\n  c: 2\n", &[]),
            ("a:\n  b: 1 # only b\n  c: 2\n", &["a.c"]),
            ("a:\n  - x # why\n  - y\n", &["a[1]"]),
            ("a:\n  # the list\n  - name: x\n    value: 1\n", &[]),
            ("a:\n  - name: x\n    # why\n    value: 1\n", &["a[0].name"]),
            ("a: [1, 2] # why\n", &[]),
            ("a:\n  # empty on purpose\n  []\nb: 2\n", &["b"]),
            ("a:\n  # the list\n  - [1, 2]\n  - [3, 4]\n", &[]),
            ("a: 1 #\n", &["a"]),
            ("#\na: 1\n", &["a"]),
            ("#\n\na: 1\n", &["a"]),
            ("a:\n  #\n  b: 1\n", &["a.b"]),
            ("a: [ # the list\n  1, 2\n]\n", &[]),
            ("a: { # the map\n  b: 1\n}\n", &[]),
            ("a: [\n  1, # one\n  2\n]\n", &["a[1]"]),
        ];
        for (values, want) in cases {
            let found: Vec<String> = unexplained(values)
                .unwrap()
                .iter()
                .map(ToString::to_string)
                .collect();
            assert_eq!(found, *want, "{values:?}");
        }
    }

    #[test]
    fn finds_a_node_of_a_file_with_its_comments() {
        let text = "releases:\n  - name: a\n    values: # all\n      x: 1\n  - name: b\n    values:\n      # why\n      y:\n        z: 2\n    other: 1\ncontributes:\n  - values: {q: 1}\n";
        let get = |path: &[Step<'_>]| node_text(text, path).unwrap();
        assert_eq!(
            get(&[Step::Key("releases"), Step::Index(0), Step::Key("values")]).as_deref(),
            Some("x: 1\n")
        );
        let b = get(&[Step::Key("releases"), Step::Index(1), Step::Key("values")]).unwrap();
        assert_eq!(b.trim_end(), "# why\ny:\n  z: 2");
        assert_eq!(
            get(&[
                Step::Key("contributes"),
                Step::Index(0),
                Step::Key("values")
            ])
            .as_deref(),
            Some("{q: 1}")
        );
        assert_eq!(
            get(&[Step::Key("releases"), Step::Index(2), Step::Key("values")]),
            None
        );
        assert_eq!(unexplained(&b).unwrap(), Vec::<FieldPath>::new());
    }

    #[test]
    fn a_flow_node_ends_where_its_collection_ends() {
        let text = "releases:\n  - values: {a: {b: 1}} # why\n    profiles: {one: {c: 2}}\n";
        let get = |path: &[Step<'_>]| node_text(text, path).unwrap();
        assert_eq!(
            get(&[
                Step::Key("releases"),
                Step::Index(0),
                Step::Key("profiles"),
                Step::Key("one")
            ])
            .as_deref(),
            Some("{c: 2}")
        );
        assert_eq!(
            get(&[Step::Key("releases"), Step::Index(0), Step::Key("values")]).as_deref(),
            Some("{a: {b: 1}} # why")
        );
    }

    #[test]
    fn values_must_be_yaml() {
        assert!(unexplained("a: [1\n").is_err());
    }
}
