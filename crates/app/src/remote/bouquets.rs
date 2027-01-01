//! Changes to the bouquets that clients want. Each is written at once.

use nn_dvb::edit::Bouquets;
use nn_dvb::{ChannelId, Lists};
use nn_web::tv::{Bouquet, Edit};
use std::path::Path;

/// `shown` is what the client numbers them by. False if it cannot be done.
pub fn apply(dir: &Path, shown: &[Bouquet], lists: &Lists, edit: Edit) -> nn_dvb::Result<bool> {
    let mut bouquets = Bouquets::load(dir)?;
    let done = change(&mut bouquets, shown, lists, edit).unwrap_or(false);
    if done {
        bouquets.save(dir, lists)?;
    }
    Ok(done)
}

fn change(bouquets: &mut Bouquets, shown: &[Bouquet], lists: &Lists, edit: Edit) -> Option<bool> {
    // None for the one with the channels no other has
    let place = |bouquets: &Bouquets, at: usize| {
        let wanted = shown.get(at)?;
        bouquets.iter().position(|bouquet| bouquet.name == wanted.name && bouquet.user == wanted.user)
    };
    Some(match edit {
        Edit::Hide(at, hidden) => bouquets.hide(place(bouquets, at)?, hidden),
        // there is no lock any more
        Edit::Lock(..) => false,
        Edit::Move(from, to) => {
            let (from, to) = (place(bouquets, from)?, place(bouquets, to)?);
            let is_own = |at| bouquets.iter().nth(at).is_some_and(|bouquet| bouquet.user);
            is_own(from) && is_own(to) && bouquets.shift(from, to)
        }
        Edit::Delete(at) => bouquets.remove(place(bouquets, at)?),
        Edit::Add(name) => {
            bouquets.create(&name);
            true
        }
        Edit::Rename(at, name) => bouquets.rename(place(bouquets, at)?, &name),
        Edit::Channels(at, wanted) => {
            let at = place(bouquets, at)?;
            set_channels(bouquets, at, &wanted, lists);
            true
        }
    })
}

/// Only the television channels of the bouquet; those for radio stay, and those the client does not see.
fn set_channels(bouquets: &mut Bouquets, at: usize, wanted: &[ChannelId], lists: &Lists) {
    for id in bouquets.channels(at, lists, false) {
        let is_shown = lists.channel(id).is_some_and(|channel| channel.present);
        if is_shown && !wanted.contains(&id) {
            bouquets.remove_channel(at, id, lists);
        }
    }
    let mut to = 0;
    for id in wanted {
        bouquets.add_channel(at, *id, lists);
        let from = bouquets.channels(at, lists, false).iter().position(|other| other == id);
        // one named twice has its place already
        if let Some(from) = from.filter(|from| *from >= to) {
            bouquets.shift_channel(at, from, to, lists, false);
            to += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_client_does_not_see_stays() {
        let dir = std::env::temp_dir().join(format!("nn-unseen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // the second was not found by the last scan
        let services = "<zapit api='4'><sat name='East' position='192'>\
            <TS id='0001' on='0001' frq='11000000' inv='2' sr='22000000' fec='3' pol='0' mod='0' sys='0'>\
            <S i='0001' n='One' t='1' f='4'/><S i='0002' n='Gone' t='1' f='2'/><S i='0003' n='Three' t='1' f='4'/>\
            </TS></sat></zapit>";
        let own = "<zapit api='4'><Bouquet name='Mine'><S i='1' t='1' on='1' s='192' frq='11000'/>\
            <S i='2' t='1' on='1' s='192' frq='11000'/></Bouquet></zapit>";
        std::fs::write(dir.join("services.xml"), services).unwrap();
        std::fs::write(dir.join("ubouquets.xml"), own).unwrap();
        let lists = nn_dvb::lists::load(&dir).unwrap();
        let id = |name: &str| *lists.channels.iter().find(|(_, channel)| channel.name == name).unwrap().0;
        let shown = [Bouquet { name: "Mine".into(), user: true, ..Bouquet::default() }];
        assert!(apply(&dir, &shown, &lists, Edit::Channels(0, vec![id("Three")])).unwrap());
        let held = Bouquets::load(&dir).unwrap().channels(0, &lists, false);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(held, [id("Three"), id("Gone")]);
    }
}
