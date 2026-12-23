use crate::message_text_parser::{Block, MAX_BLOCK_DEPTH, parse_message_text};

#[test]
fn r1_2_m2_deep_nesting_is_capped_and_drops_safely() {
    for input in deep_nesting_inputs() {
        let parsed = parse_message_text(&input, false);
        assert!(!parsed.blocks.is_empty());
        assert!(block_depth(&parsed.blocks) <= MAX_BLOCK_DEPTH + 1);
        let copy = parsed.clone();
        assert_eq!(parsed, copy);
        drop(parsed);
        drop(copy);
    }
}

fn deep_nesting_inputs() -> Vec<String> {
    vec![
        format!("{}x", "> ".repeat(10_000)),
        format!("{}x", "- ".repeat(10_000)),
        format!("{}x", "> - ".repeat(5_000)),
    ]
}

fn block_depth(blocks: &[Block]) -> usize {
    let mut max = 0usize;
    let mut stack: Vec<(&[Block], usize)> = vec![(blocks, 1)];
    while let Some((blocks, depth)) = stack.pop() {
        max = max.max(depth);
        for block in blocks {
            match block {
                Block::Quote(inner) => stack.push((inner, depth + 1)),
                Block::List(list) => {
                    for item in &list.items {
                        stack.push((&item.blocks, depth + 1));
                    }
                }
                _ => {}
            }
        }
    }
    max
}
