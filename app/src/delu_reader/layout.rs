//! Stacking of margin cards: each card wants to sit level with its paragraph, and later
//! cards are pushed down so none overlap.

/// A card's wish: the top it would like and its height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Want {
    pub(crate) top: f32,
    pub(crate) height: f32,
}

/// Final tops, in the order given (callers sort by `top` first). `gap` is the space kept
/// between neighbours.
pub(crate) fn stack(wants: &[Want], gap: f32) -> Vec<f32> {
    let mut next_free = f32::MIN;
    wants
        .iter()
        .map(|w| {
            let top = w.top.max(next_free);
            next_free = top + w.height + gap;
            top
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(top: f32, height: f32) -> Want {
        Want { top, height }
    }

    #[test]
    fn apart_cards_stay_put() {
        assert_eq!(stack(&[w(0., 50.), w(100., 50.)], 8.), vec![0., 100.]);
    }

    #[test]
    fn colliding_cards_are_pushed_down() {
        assert_eq!(stack(&[w(0., 50.), w(20., 50.), w(30., 10.)], 8.), vec![0., 58., 116.]);
    }

    #[test]
    fn empty_is_empty() {
        assert!(stack(&[], 8.).is_empty());
    }
}
