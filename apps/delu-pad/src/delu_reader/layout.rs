//! Stacking of margin cards: each card wants to sit at the top of its block, and later
//! cards are pushed down so none overlap (design-notes section 5: earlier notes never move).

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
        assert_eq!(
            stack(&[w(0., 50.), w(20., 50.), w(30., 10.)], 8.),
            vec![0., 58., 116.]
        );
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
    fn a_tall_open_card_pushes_later_cards_down_and_never_earlier_ones_up() {
        // the middle card is open and tall: as in the mockup, only the notes after it make way
        let wants = [w(100., 70.), w(120., 190.), w(160., 70.)];
        assert_eq!(stack(&wants, 12.), vec![100., 182., 384.]);
    }

    #[test]
    fn empty_is_empty() {
        assert!(stack(&[], 8.).is_empty());
    }
}
