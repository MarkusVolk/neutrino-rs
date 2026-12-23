//! Which tuner takes a channel, and who has to give one up for it. Only decides; nothing is tuned here.

use crate::tuners::{Delivery, FrontendConfig, Mode, Tuner, TunerId, Tuners};
use crate::{ChannelId, Lists, TransponderId};

/// What a tuner is used for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Use {
    Live,
    Recording,
    /// What the viewer may have missed of live TV.
    Timeshift,
    /// To another device.
    Stream,
    Pip,
    /// The guide scan in the background.
    Guide,
    /// A short look at a channel for the web interface.
    Web,
}

impl Use {
    /// Who gives way to this one, the first soonest. A recording rather zaps the live picture away than end a
    /// stream; a stream does neither.
    fn displaces(self) -> &'static [Self] {
        match self {
            Self::Recording => &[Self::Guide, Self::Web, Self::Pip, Self::Timeshift, Self::Live, Self::Stream],
            Self::Live | Self::Stream => &[Self::Guide, Self::Web, Self::Pip, Self::Timeshift],
            Self::Pip | Self::Timeshift => &[Self::Guide, Self::Web],
            Self::Web => &[Self::Guide],
            Self::Guide => &[],
        }
    }

    /// There is only one of these, so a new one lets go of the tuner of the last.
    fn moves(self) -> bool {
        matches!(self, Self::Live | Self::Timeshift | Self::Pip | Self::Guide)
    }
}

/// What a channel asks of a tuner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Demand {
    pub channel: ChannelId,
    pub transponder: TransponderId,
    pub position: i16,
    pub delivery: Delivery,
    /// In kHz.
    pub frequency: u32,
    pub vertical: bool,
}

impl Demand {
    /// None for a web channel and one whose transponder is gone: neither needs a tuner.
    pub fn of(lists: &Lists, channel: ChannelId) -> Option<Self> {
        use crate::lists::Tuning;
        let transponder = lists.transponders.get(&lists.channel(channel)?.transponder?)?;
        let (frequency, vertical) = match &transponder.tuning {
            Tuning::Satellite(satellite) => (satellite.frequency, satellite.vertical),
            Tuning::Cable(cable) => (cable.frequency, false),
            Tuning::Terrestrial(terrestrial) => (terrestrial.frequency, false),
        };
        let (position, delivery) = (transponder.position, transponder.tuning.delivery());
        Some(Self { channel, transponder: transponder.id, position, delivery, frequency, vertical })
    }
}

/// A tuner in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Task {
    pub kind: Use,
    pub tuner: TunerId,
    pub demand: Demand,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub tuner: TunerId,
    /// Nobody else is on it, so it may be tuned; otherwise it is on the transponder already.
    pub alone: bool,
    /// These have to end first. Live TV need not go dark: it can follow to the channel that took its tuner.
    pub ends: Vec<Task>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No tuner is set up for this satellite or kind of signal.
    NotReceivable,
    Busy,
}

/// A tuner of its own, or a master with those linked to it.
struct Group<'a> {
    config: &'a FrontendConfig,
    head: &'a Tuner,
    /// In the order they are given away; true for those with a cable of their own.
    members: Vec<(TunerId, bool)>,
    /// Some share a cable.
    looped: bool,
    rotor: bool,
    one_channel_each: bool,
}

impl Group<'_> {
    fn has_twin(&self, tuner: TunerId) -> bool {
        self.members.contains(&(tuner, true))
    }

    /// Whether one tuner can serve both.
    fn same(&self, a: &Demand, b: &Demand) -> bool {
        if self.one_channel_each { a.channel == b.channel } else { a.transponder == b.transponder }
    }

    /// Whether the two can be received at once, each at its place.
    fn agree(&self, (at, a): (TunerId, &Demand), (other, b): (TunerId, &Demand)) -> bool {
        if at == other {
            return self.same(a, b);
        }
        if self.rotor && a.position != b.position {
            return false;
        }
        !self.looped || self.has_twin(at) || self.has_twin(other) || self.same_cable_part(a, b)
    }

    /// A cable carries one satellite, polarisation and band at a time.
    fn same_cable_part(&self, a: &Demand, b: &Demand) -> bool {
        if !self.head.deliveries.satellite() {
            return true;
        }
        let part = |demand: &Demand| {
            let lnb = self.config.satellites.get(&demand.position).map(|setup| setup.lnb).unwrap_or_default();
            (demand.position, demand.vertical, lnb.high_band(demand.frequency))
        };
        part(a) == part(b)
    }

    fn receives(&self, demand: &Demand) -> bool {
        self.head.can_receive(demand.delivery, demand.position)
    }
}

impl Tuners {
    fn groups(&self) -> Vec<Group<'_>> {
        let heads = self.list.iter().filter(|tuner| matches!(tuner.config.mode, Mode::Own | Mode::Master));
        heads.map(|head| self.group(head)).collect()
    }

    fn group<'a>(&'a self, head: &'a Tuner) -> Group<'a> {
        let config = &head.config;
        let linked = |twins: bool| {
            let to_head = move |tuner: &&Tuner| match tuner.config.mode {
                Mode::Loop(master) if !twins => master == head.id.number,
                Mode::Twin(master) if twins => master == head.id.number,
                _ => false,
            };
            let same_kind = |tuner: &&Tuner| tuner.deliveries.satellite() == head.deliveries.satellite();
            let has_links = config.mode == Mode::Master;
            self.list.iter().filter(move |_| has_links).filter(to_head).filter(same_kind).map(move |t| (t.id, twins))
        };
        let mut members = vec![(head.id, false)];
        members.extend(linked(false));
        let looped = members.len() > 1;
        members.extend(linked(true));
        Group { config, head, members, looped, rotor: config.has_rotor(), one_channel_each: self.one_channel_each }
    }

    /// The tuner for a channel. `now` is all that tuners are used for, also by the one that asks. What live TV
    /// has does not belong into it while the box is in standby.
    pub fn choose(&self, wanted: &Demand, kind: Use, now: &[Task]) -> Result<Grant, Refusal> {
        let groups: Vec<_> = self.groups().into_iter().filter(|group| group.receives(wanted)).collect();
        if groups.is_empty() {
            return Err(Refusal::NotReceivable);
        }
        let others = || now.iter().filter(|task| !(kind.moves() && task.kind == kind));
        let mut best = None;
        for (group, tuner) in groups.iter().flat_map(|group| group.members.iter().map(move |&(id, _)| (group, id))) {
            let in_group = |task: &&Task| group.members.iter().any(|&(id, _)| id == task.tuner);
            let in_way = |task: &&Task| !group.agree((tuner, wanted), (task.tuner, &task.demand));
            let ends: Vec<Task> = others().filter(in_group).filter(in_way).copied().collect();
            let rank = |task: &Task| kind.displaces().iter().position(|&other| other == task.kind);
            let Some(ranks) = ends.iter().map(rank).collect::<Option<Vec<_>>>() else { continue };

            let on_it = |task: &&Task| task.tuner == tuner && group.same(wanted, &task.demand);
            let place =
                match (now.iter().filter(on_it).any(|task| task.kind == Use::Live), now.iter().any(|t| on_it(&t))) {
                    (true, _) => 0,
                    (_, true) => 1,
                    _ => 2,
                };
            // as few as possible of those that mind least; then the first in order
            let cost = (ranks.iter().max().map(|rank| rank + 1), ranks.len(), place);
            if best.as_ref().is_none_or(|(least, _)| cost < *least) {
                let alone = !others().any(|task| on_it(&task));
                best = Some((cost, Grant { tuner, alone, ends }));
            }
        }
        best.map(|(_, grant)| grant).ok_or(Refusal::Busy)
    }

    /// Whether the tuners could receive all of these at once, whatever they do now.
    pub fn fit(&self, demands: &[Demand]) -> bool {
        let groups = self.groups();
        let mut distinct: Vec<&Demand> = Vec::new();
        for demand in demands {
            let shared = |known: &&Demand| match self.one_channel_each {
                true => known.channel == demand.channel,
                false => known.transponder == demand.transponder,
            };
            if !distinct.iter().any(shared) {
                distinct.push(demand);
            }
        }
        // more than there are tuners need not be tried
        distinct.len() <= self.list.len() && assign(&distinct, &groups, &mut Vec::new())
    }
}

/// Tries every place for the first one, then the same for the rest.
fn assign<'a>(demands: &[&'a Demand], groups: &[Group], placed: &mut Vec<(TunerId, &'a Demand)>) -> bool {
    let Some((&demand, rest)) = demands.split_first() else { return true };
    for group in groups.iter().filter(|group| group.receives(demand)) {
        for &(tuner, _) in &group.members {
            let in_group = |&&(other, _): &&(TunerId, &Demand)| group.members.iter().any(|&(id, _)| id == other);
            let free = placed.iter().all(|&(other, _)| other != tuner);
            if free && placed.iter().filter(in_group).all(|&other| group.agree((tuner, demand), other)) {
                placed.push((tuner, demand));
                if assign(rest, groups, placed) {
                    return true;
                }
                placed.pop();
            }
        }
    }
    false
}

#[cfg(test)]
mod tests;
