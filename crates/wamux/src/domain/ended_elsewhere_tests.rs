//! #310: a call another device ended, routed through `map_event`, so each test
//! also proves the event no longer falls into the RawEvent catch-all.

use std::str::FromStr;

use wacore::types::call::{CallEndedElsewhere, ElsewhereOutcome};
use wacore::types::events::Event;
use whatsapp_rust::Jid;

use crate::domain::event_mapping::map_event;
use crate::proto::v1 as pb;
use crate::proto::v1::call_event::Action;
use crate::proto::v1::event_envelope::Event as PbEvent;

const CALLER: &str = "100000000000001@lid";
const CALL_ID: &str = "00AB12CD34EF5678";

/// The one CallEvent the event maps to; anything else is a failure.
fn call_of(event: Event) -> pb::CallEvent {
    match map_event(&event).as_slice() {
        [PbEvent::Call(call)] => call.clone(),
        other => panic!("expected one CallEvent, got {other:?}"),
    }
}

fn ended(outcome: ElsewhereOutcome) -> Event {
    Event::CallEndedElsewhere(CallEndedElsewhere::new(
        Jid::from_str(CALLER).expect("test jid"),
        CALL_ID.to_string(),
        wacore::time::from_secs(1_791_550_000).expect("test instant"),
        outcome,
    ))
}

fn action(outcome: pb::ElsewhereOutcome) -> Option<Action> {
    Some(Action::EndedElsewhere(pb::CallEndedElsewhere {
        outcome: outcome as i32,
    }))
}

/// Who, which call, when (ms) and the outcome. Everything a `<call>` stanza
/// would add is absent in the library's event and stays unset.
#[test]
fn call_accepted_elsewhere_is_a_call_event() {
    let expected = pb::CallEvent {
        from: Some(pb::Jid {
            value: CALLER.to_string(),
        }),
        call_id: CALL_ID.to_string(),
        timestamp: 1_791_550_000_000,
        action: action(pb::ElsewhereOutcome::Accepted),
        ..pb::CallEvent::default()
    };
    assert_eq!(call_of(ended(ElsewhereOutcome::Accepted)), expected);
}

#[test]
fn call_rejected_elsewhere_keeps_its_outcome() {
    let call = call_of(ended(ElsewhereOutcome::Rejected));
    assert_eq!(call.action, action(pb::ElsewhereOutcome::Rejected));
}
