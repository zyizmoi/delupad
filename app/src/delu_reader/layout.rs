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

/// Like [`stack`], but the card at `keep` (the open one) stays level with its paragraph and the
/// cards above it give way upward instead: a card that grows when opened pushes its neighbours
/// apart rather than sliding itself away from its text.
pub(crate) fn stack_around(wants: &[Want], gap: f32, keep: Option<usize>) -> Vec<f32> {
    let mut tops = stack(wants, gap);
    let Some(k) = keep.filter(|k| *k < wants.len()) else { return tops };
    tops[k] = wants[k].top;
    let mut limit = tops[k] - gap;
    for i in (0..k).rev() {
        tops[i] = tops[i].min(limit - wants[i].height);
        limit = tops[i] - gap;
    }
    let mut free = tops[k] + wants[k].height + gap;
    for i in k + 1..wants.len() {
        tops[i] = wants[i].top.max(free);
        free = tops[i] + wants[i].height + gap;
    }
    tops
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

    /// The seed essay in a 1000 px window: a paragraph is about 140 px tall with 20 px between,
    /// two notes sit in the first (the second quote is on its third line), none in the second,
    /// one each in the third and fourth. Compact cards are about 70 px, an open one 190 px.
    #[test]
    fn cards_sit_level_with_their_own_paragraphs() {
        let wants = [w(2., 70.), w(64., 70.), w(330., 70.), w(490., 70.)];
        let tops = stack(&wants, 12.);
        // the second is pushed below the first; the others keep their own paragraph's top
        assert_eq!(tops, vec![2., 84., 330., 490.]);
    }

    #[test]
    fn a_far_card_is_never_pulled_up_to_fill_a_gap() {
        let tops = stack(&[w(300., 70.), w(900., 70.)], 12.);
        assert_eq!(tops, vec![300., 900.]);
    }

    #[test]
    fn an_open_card_stays_put_and_its_neighbours_move_away() {
        // three notes close together; the middle one is open and tall
        let wants = [w(100., 70.), w(120., 190.), w(160., 70.)];
        let plain = stack(&wants, 12.);
        assert_eq!(plain, vec![100., 182., 384.]);
        let around = stack_around(&wants, 12., Some(1));
        assert_eq!(around, vec![38., 120., 322.]);
        // no overlaps
        for p in around.windows(2).zip(wants.windows(2)) {
            assert!(p.0[0] + p.1[0].height + 12. <= p.0[1] + 0.001);
        }
    }

    #[test]
    fn stack_around_without_a_selection_is_stack() {
        let wants = [w(0., 50.), w(20., 50.)];
        assert_eq!(stack_around(&wants, 8., None), stack(&wants, 8.));
        assert_eq!(stack_around(&wants, 8., Some(9)), stack(&wants, 8.));
    }

    #[test]
    fn empty_is_empty() {
        assert!(stack(&[], 8.).is_empty());
    }
}
