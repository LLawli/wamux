use std::str::FromStr;

use whatsapp_rust::Jid as LibJid;

use super::*;

const CALLER: &str = "100000000000001@lid";

fn offer(call_id: &str, offline: bool) -> IncomingCall {
    let caller = LibJid::from_str(CALLER).expect("test jid parses");
    IncomingCall::builder()
        .from(caller.clone())
        .stanza_id("STANZA".to_string())
        .timestamp(wacore::time::from_secs(1_796_000_000).expect("test instant"))
        .offline(offline)
        .action(CallAction::Offer {
            call_id: call_id.to_string(),
            call_creator: caller,
            caller_pn: None,
            caller_country_code: None,
            device_class: None,
            joinable: false,
            is_video: false,
            audio: Vec::new(),
            group_jid: None,
        })
        .build()
}

fn claim(offers: &mut RingingOffers, call_id: &str) -> Result<IncomingCall, WamuxError> {
    let creator = Jid::parse(CALLER).expect("test jid parses");
    offers.claim(call_id, &creator, false)
}

#[test]
fn an_offer_replayed_offline_is_not_kept() {
    let mut offers = RingingOffers::default();
    offers.retain_offer(&offer("A", true));
    assert!(matches!(
        claim(&mut offers, "A"),
        Err(WamuxError::NotFound(_))
    ));
}

#[test]
fn the_oldest_offer_makes_room_at_the_cap() {
    let mut offers = RingingOffers::default();
    for number in 0..=MAX_RINGING_OFFERS {
        offers.retain_offer(&offer(&number.to_string(), false));
    }
    assert!(claim(&mut offers, "0").is_err());
    assert!(claim(&mut offers, "1").is_ok());
    assert!(claim(&mut offers, &MAX_RINGING_OFFERS.to_string()).is_ok());
}

#[test]
fn a_repeated_offer_is_kept_once() {
    let mut offers = RingingOffers::default();
    offers.retain_offer(&offer("A", false));
    offers.retain_offer(&offer("A", false));
    assert!(claim(&mut offers, "A").is_ok());
    assert!(claim(&mut offers, "A").is_err());
}
