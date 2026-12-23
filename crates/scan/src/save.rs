//! Puts what was found into the lists.

use crate::names;
use crate::scan::Request;
use nn_dvb::edit::{Bouquets, Scanned, Services, save_web_numbers};
use nn_dvb::lists::{self, Transponder, Tuning};
use nn_dvb::sources::Kind;
use nn_dvb::{ChannelId, Result as Done};
use std::collections::{HashMap, HashSet};

/// What happens to the bouquets of the providers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Merge {
    /// Those of the satellite are made anew. A single transponder does not take the others away.
    Replace,
    Keep,
    /// Missing channels are added.
    #[default]
    Update,
    /// All go into one bouquet with the name of the satellite.
    Satellite,
}

/// What was found on one satellite.
#[derive(Debug)]
pub struct Result {
    kind: Kind,
    name: String,
    position: i16,
    by_hand: bool,
    pub scanned: Vec<Scanned>,
    /// How many frequencies that were.
    pub transponders: usize,
    /// By provider, in the order they were found.
    providers: Vec<(String, Vec<ChannelId>)>,
    network: Option<Numbers>,
}

#[derive(Debug)]
struct Numbers {
    name: String,
    /// By `ChannelId::without_place`; the first that has a channel counts.
    lists: [HashMap<u64, u16>; 2],
}

impl Result {
    pub fn new(kind: Kind, name: &str, position: i16, by_hand: bool) -> Self {
        let (scanned, providers) = (Vec::new(), Vec::new());
        Self { kind, name: name.to_owned(), position, by_hand, scanned, transponders: 0, providers, network: None }
    }

    pub fn provided(&mut self, provider: String, id: ChannelId) {
        let provider = names::bouquet(self.kind, self.position, &provider);
        match self.providers.iter_mut().find(|(name, _)| *name == provider) {
            Some((_, channels)) => channels.push(id),
            None => self.providers.push((provider, vec![id])),
        }
    }

    /// Lists made by hand do not tell circular polarisation from linear; the network does.
    pub fn set_circular(&mut self, found: &Transponder) {
        let Tuning::Satellite(told) = &found.tuning else { return };
        for scanned in self.scanned.iter_mut().filter(|scanned| scanned.transponder.id == found.id) {
            if let Tuning::Satellite(satellite) = &mut scanned.transponder.tuning
                && satellite.vertical == told.vertical
            {
                satellite.circular = told.circular;
            }
        }
    }

    pub fn number(&mut self, name: Option<String>, numbers: HashMap<u64, u16>, hd: HashMap<u64, u16>) {
        if !numbers.is_empty() {
            let name = name.unwrap_or_else(|| self.name.clone());
            self.network = Some(Numbers { name, lists: [hd, numbers] });
        }
    }
}

/// The channels first: if the bouquets cannot be written, nothing found is lost.
pub fn save(request: &Request, results: Vec<Result>) -> Done<()> {
    let dir = &request.lists;
    let mut services = Services::load(dir)?;
    for result in &results {
        let known = services.has_channels(result.position);
        for scanned in &result.scanned {
            services.add_scanned(&result.name, scanned, known);
        }
    }
    if request.reset_numbers || results.iter().any(|result| result.network.is_some()) {
        services.reset_numbers();
    }
    services.save(dir)?;
    let lists = lists::load_with(dir, request.keep_numbers, &request.web)?;

    let mut bouquets = Bouquets::load(dir)?;
    for result in &results {
        // bad weather is no reason to lose the bouquets
        let replaces = !result.providers.is_empty() && !(result.by_hand && result.transponders < 2);
        if request.merge == Merge::Replace && replaces {
            // the positions of cable providers are not to be relied on
            bouquets.clear_provided((!lists.cable_only()).then_some(result.position));
        }
    }
    let mut numbers = HashMap::new();
    let mut used = HashSet::new();
    for result in results {
        match request.merge {
            Merge::Keep => {}
            Merge::Replace | Merge::Update => bouquets.provide(&result.providers, &lists),
            Merge::Satellite => {
                let all = result.providers.into_iter().flat_map(|(_, channels)| channels).collect();
                bouquets.provide(&[(result.name, all)], &lists);
            }
        }
        let Some(network) = result.network else { continue };
        let mut order: Vec<(u16, ChannelId)> = Vec::new();
        for channel in lists.channels.values().filter(|c| c.present && c.position == result.position) {
            let found = network.lists.iter().find_map(|list| list.get(&channel.id.without_place()));
            if let Some(&number) = found {
                order.push((number, channel.id));
            }
        }
        order.sort_unstable();
        for &(number, id) in &order {
            // a second one with this number gets another
            if used.insert((lists.channels[&id].is_radio(), number)) {
                numbers.insert(id, number.into());
            }
        }
        let order: Vec<ChannelId> = order.into_iter().map(|(_, id)| id).collect();
        bouquets.number(&network.name, &order, &lists);
    }
    bouquets.save(dir, &lists)?;

    services.give_numbers(&numbers);
    services.save(dir)?;
    // the order of the bouquets makes the numbers
    let lists = lists::load_with(dir, request.keep_numbers, &request.web)?;
    services.set_numbers(&lists);
    services.save(dir)?;
    if request.keep_numbers {
        save_web_numbers(dir, &lists)?;
    }
    Ok(())
}
