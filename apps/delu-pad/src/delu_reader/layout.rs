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

/// Like [`stack`], but the card at `open` keeps its own top: the cards above it give way upward and
/// the cards below move down (DESIGN.md, "The open note stays level with its paragraph"). If making
/// room above would push a card off the top of the margin, the plain downward stack is used instead.
pub(crate) fn stack_around(wants: &[Want], gap: f32, open: Option<usize>) -> Vec<f32> {
    let Some(p) = open.filter(|p| *p < wants.len()) else {
        return stack(wants, gap);
    };
    let mut tops: Vec<f32> = wants.iter().map(|w| w.top).collect();
    let mut limit = wants[p].top - gap;
    for i in (0..p).rev() {
        tops[i] = wants[i].top.min(limit - wants[i].height);
        limit = tops[i] - gap;
    }
    if tops.first().is_some_and(|t| *t < 0.) {
        return stack(wants, gap);
    }
    let mut next_free = wants[p].top + wants[p].height + gap;
    for i in p + 1..wants.len() {
        tops[i] = wants[i].top.max(next_free);
        next_free = tops[i] + wants[i].height + gap;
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
    fn the_open_card_stays_level_and_the_cards_above_give_way_upward() {
        // two notes in one paragraph: the open second one keeps its top, the first moves up
        let wants = [w(200., 70.), w(202., 190.), w(300., 70.)];
        assert_eq!(stack_around(&wants, 19., Some(1)), vec![113., 202., 411.]);
        // nothing open: the plain stack
        assert_eq!(stack_around(&wants, 19., None), stack(&wants, 19.));
    }

    #[test]
    fn a_far_card_above_is_not_moved_and_an_open_one_never_leaves_the_top() {
        let wants = [w(10., 70.), w(400., 190.)];
        assert_eq!(stack_around(&wants, 19., Some(1)), vec![10., 400.]);
        // no room above: the open card gives way instead of a card leaving the margin
        let wants = [w(0., 70.), w(10., 190.)];
        assert_eq!(stack_around(&wants, 19., Some(1)), vec![0., 89.]);
    }

    #[test]
    fn empty_is_empty() {
        assert!(stack(&[], 8.).is_empty());
        assert!(stack_around(&[], 8., Some(0)).is_empty());
    }
}
