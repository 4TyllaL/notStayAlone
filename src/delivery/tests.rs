//! SA-043: cada mensagem aceita termina em exatamente um resultado visível.

use super::*;

fn answered(text: &str, failed: bool) -> Delivery {
    let mut d = Delivery::default();
    let id = d.send().unwrap();
    assert_eq!(d.arrived(id), Some(true));
    d.ready(text.into(), failed);
    d
}

#[test]
fn a_visible_mascot_shows_the_result_exactly_once() {
    let mut d = answered("Oi!", false);
    assert_eq!(d.step(true, false, true), Step::Show("Oi!".into()));
    assert_eq!(d.step(true, false, true), Step::Nothing);
}

#[test]
fn a_hidden_mascot_notifies_once_and_keeps_the_result() {
    for failed in [false, true] {
        let mut d = answered("Oi!", failed);
        assert_eq!(d.step(false, true, true), Step::Notify { failed });
        assert_eq!(d.step(false, true, true), Step::Nothing);
        assert_eq!(d.step(true, false, true), Step::Show("Oi!".into()));
    }
}

#[test]
fn falling_or_being_dragged_just_waits() {
    let mut d = answered("Oi!", false);
    assert_eq!(d.step(false, false, true), Step::Nothing);
    assert_eq!(d.step(true, false, true), Step::Show("Oi!".into()));
}

#[test]
fn only_one_message_at_a_time_and_it_stays_pending() {
    let mut d = Delivery::default();
    let id = d.send().unwrap();
    assert_eq!(d.send(), None);
    assert!(d.thinking());
    assert_eq!(d.step(true, false, true), Step::Thinking);
    assert_eq!(d.step(true, false, true), Step::Nothing); // dispensado com um clique: não volta
    d.step(false, true, true);
    assert_eq!(d.step(true, false, true), Step::Thinking); // escondeu e voltou: mostra de novo
    assert_eq!(d.step(true, false, false), Step::Nothing); // outro balão na tela
    assert_eq!(d.step(false, true, true), Step::Nothing);
    d.arrived(id);
    assert!(!d.thinking() && d.send().is_some());
}

#[test]
fn a_repeated_or_unknown_reply_is_ignored() {
    let mut d = Delivery::default();
    let id = d.send().unwrap();
    assert_eq!(d.arrived(id + 100), None);
    assert!(d.thinking());
    assert_eq!(d.arrived(id), Some(true));
    assert_eq!(d.arrived(id), None);
}

#[test]
fn a_reply_to_an_old_conversation_is_shown_but_marked() {
    let mut d = Delivery::default();
    let id = d.send().unwrap();
    d.new_conversation();
    assert_eq!(d.arrived(id), Some(false));
    d.ready("Oi!".into(), false);
    assert_eq!(d.step(true, false, true), Step::Show("Oi!".into()));
}

#[test]
fn an_undelivered_result_is_not_overwritten_by_the_next_one() {
    let mut d = answered("primeira", true);
    d.step(false, true, true);
    let id = d.send().unwrap();
    d.arrived(id);
    d.ready("segunda".into(), false);
    assert_eq!(d.step(false, true, true), Step::Notify { failed: true });
    assert_eq!(d.step(true, false, true), Step::Show("primeira\nsegunda".into()));
}

#[test]
fn the_thinking_bubble_outlasts_the_longest_request() {
    assert!(u128::from(crate::bubble::THINKING_MS) > crate::child::TIMEOUT.as_millis());
}

#[test]
fn a_message_typed_while_busy_stays_in_the_box() {
    use crate::chat::outgoing;
    assert_eq!(outgoing("oi".into(), false), Some(("oi".into(), true)));
    assert_eq!(outgoing("oi".into(), true), Some((String::new(), false)));
    assert_eq!(outgoing(String::new(), true), None);
}
