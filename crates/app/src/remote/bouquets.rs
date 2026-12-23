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

/// Only the television channels of the bouquet; those for radio stay.
fn set_channels(bouquets: &mut Bouquets, at: usize, wanted: &[ChannelId], lists: &Lists) {
    for id in bouquets.channels(at, lists, false) {
        if !wanted.contains(&id) {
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
