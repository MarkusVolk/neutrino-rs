//! The satellite finder: the signal of a transponder all the time, and the motor that turns the dish by hand.

use super::quick::Order;
use super::scan::ScanOrder;
use super::setup::{Does, Line};
use super::*;
use nn_dvb::sources::Kind;
use nn_scan::{Aim, Motor, REFERENCE};
use nn_ui::{Fact, Shortcut};

/// One unit of the way when it goes by time.
const UNIT: Duration = Duration::from_millis(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Moves {
    Steps,
    /// Until the signal is best.
    ToBest,
    /// Until it is stopped.
    On,
    Timed,
}

impl Moves {
    const ALL: [(Self, &str); 4] = [
        (Self::Steps, "dish.steps"),
        (Self::ToBest, "dish.to_best"),
        (Self::On, "dish.on"),
        (Self::Timed, "dish.timed"),
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DishOrder {
    /// True is west, and more.
    Move(bool),
    Number(bool),
    Width(bool),
    Stop,
    Turn,
    Store,
    /// It was asked whether another satellite may lose the number.
    StoreNow,
    Moves,
    Name,
    Tell(Motor),
}

pub(super) struct Dish {
    /// Of the position the motor knows.
    number: u8,
    /// The one the satellite has.
    own: u8,
    moves: Moves,
    width: u8,
    /// Steps to the west since the last known position.
    gone: i32,
    drives: bool,
    /// What the network calls itself, once it is known.
    name: Option<String>,
}

impl Dish {
    fn new(number: u8) -> Self {
        let own = number.max(1);
        Self { number: own, own, moves: Moves::Steps, width: 1, gone: 0, drives: false, name: None }
    }

    pub fn stopped(&mut self) {
        self.drives = false;
    }

    pub fn found(&mut self, name: String, position: Option<i16>) {
        let place = position.map(|at| {
            let side = if at < 0 { "W" } else { "E" };
            format!("{}.{}°{side}", at.unsigned_abs() / 10, at.unsigned_abs() % 10)
        });
        let known: Vec<_> = [Some(name).filter(|name| !name.is_empty()), place].into_iter().flatten().collect();
        self.name = Some(if known.is_empty() { "-".to_owned() } else { known.join(", ") });
    }
}

impl State {
    pub(super) fn has_no_satellite(&self) -> bool {
        self.setup.as_ref().is_none_or(|setup| setup.chosen(Kind::Satellite).is_none())
    }

    pub(super) fn finder_line(&self, disabled: bool, colour: Option<Colour>) -> Line {
        let item = self.named("motorcontrol.head", "menu.hint_scan_satfind");
        let name = self.text("dish.finder").to_owned();
        let disabled = disabled || self.is_taken();
        (MenuItem { name, disabled, key: colour.map(Shortcut::Colour), ..item }, Does::Do(Order::Finder))
    }

    /// GUI-SCAN-18: with the transponder of the search by hand.
    pub(super) fn show_finder(&mut self) -> Vec<Effect> {
        let mut effects = self.test_signal(Kind::Satellite);
        let position = self.watched().map(|transponder| transponder.position);
        let motor = position.and_then(|position| {
            let mut tuners = self.setup.as_ref()?.tuners.list.iter();
            tuners.find_map(|tuner| tuner.config.satellites.get(&position).map(|setup| setup.motor).filter(|n| *n != 0))
        });
        let title = self.text("dish.finder").to_owned();
        let Some(scan) = &mut self.scanning else { return effects };
        scan.dish = Some(Dish::new(motor.unwrap_or(0)));
        if let Some(Content::Scanning(screen)) = self.layers.last_mut().map(|layer| &mut layer.content) {
            screen.set_title(title);
        }
        effects.extend(self.update_scan_window());
        effects
    }

    fn dish(&mut self) -> Option<&mut Dish> {
        self.scanning.as_mut().filter(|scan| !scan.is_over())?.dish.as_mut()
    }

    fn moves_text(&self, moves: Moves) -> &str {
        Moves::ALL.iter().find(|(known, _)| *known == moves).map_or("", |(_, key)| self.text(key))
    }

    fn width_text(&self, dish: &Dish) -> String {
        match dish.moves {
            Moves::Steps => dish.width.to_string(),
            Moves::Timed => format!("{} ms", (UNIT * dish.width.into()).as_millis()),
            Moves::ToBest | Moves::On => "-".to_owned(),
        }
    }

    pub(super) fn dish_facts(&self, dish: &Dish) -> Vec<Fact> {
        let line = |key: &str, value: String| Fact::Line(self.label(key), value);
        let drives = self.text(if dish.drives { "dish.drives" } else { "dish.stands" }).to_owned();
        vec![
            Fact::Gap,
            line("dish.motor", drives),
            line("dish.number", dish.number.to_string()),
            line("dish.moves", self.moves_text(dish.moves).to_owned()),
            line("dish.width", self.width_text(dish)),
            line("dish.gone", dish.gone.to_string()),
            line("motorcontrol.network", dish.name.clone().unwrap_or_default()),
            Fact::Gap,
            Fact::Text(self.text("dish.keys").to_owned()),
        ]
    }

    /// The keys are those of the old program; all it can do is in the list on OK as well.
    pub(super) fn act_on_dish(&mut self, action: Action) -> Vec<Effect> {
        let colour = |colour: Colour| matches!(&action, Action::Command(name) if name == colour.name());
        let order = match &action {
            Action::Left | Action::Digit(1) => DishOrder::Move(true),
            Action::Right | Action::Digit(3) => DishOrder::Move(false),
            Action::Up => DishOrder::Number(true),
            Action::Down => DishOrder::Number(false),
            Action::Digit(6) => DishOrder::Width(true),
            Action::Digit(9) => DishOrder::Width(false),
            Action::Digit(2) | Action::Stop => DishOrder::Stop,
            Action::Digit(5) => DishOrder::Store,
            Action::Digit(7) => DishOrder::Turn,
            Action::Info => DishOrder::Name,
            Action::Confirm | Action::Context | Action::Digit(0) => return self.show_dish_menu(),
            Action::Back => return self.leave_scan(),
            Action::MainMenu => {
                let mut effects = self.leave_scan();
                effects.extend(self.close_menus());
                return effects;
            }
            _ if colour(Colour::Red) => DishOrder::Stop,
            _ if colour(Colour::Green) => DishOrder::Store,
            _ if colour(Colour::Yellow) => DishOrder::Turn,
            _ if colour(Colour::Blue) => DishOrder::Moves,
            _ => return Vec::new(),
        };
        self.dish_order(order)
    }

    fn show_dish_menu(&mut self) -> Vec<Effect> {
        let line = |key: &str, order| (MenuItem::entry(self.text(key)), Some(Order::Dish(order)));
        let coloured = |colour, key: &str, order| {
            let (item, order) = line(key, order);
            (MenuItem { key: Some(Shortcut::Colour(colour)), ..item }, order)
        };
        let gap = || (MenuItem::separator(), None);
        let entries = vec![
            line("dish.west", DishOrder::Move(true)),
            line("dish.east", DishOrder::Move(false)),
            coloured(Colour::Red, "dish.stop", DishOrder::Stop),
            coloured(Colour::Blue, "dish.next_moves", DishOrder::Moves),
            line("dish.wider", DishOrder::Width(true)),
            line("dish.narrower", DishOrder::Width(false)),
            coloured(Colour::Yellow, "dish.turn", DishOrder::Turn),
            coloured(Colour::Green, "dish.store", DishOrder::Store),
            line("dish.name", DishOrder::Name),
            gap(),
            line("dish.west_limit", DishOrder::Tell(Motor::Limit(true))),
            line("dish.east_limit", DishOrder::Tell(Motor::Limit(false))),
            line("dish.limits_on", DishOrder::Tell(Motor::Limits(true))),
            line("dish.limits_off", DishOrder::Tell(Motor::Limits(false))),
            line("dish.reference", DishOrder::Tell(Motor::Turn(REFERENCE))),
            line("dish.recount", DishOrder::Tell(Motor::Recount)),
        ];
        let title = self.text("dish.finder").to_owned();
        self.show_choice(&title, entries, 0)
    }

    pub(super) fn dish_order(&mut self, order: DishOrder) -> Vec<Effect> {
        let taken = match order {
            DishOrder::Store => self.satellite_with_number(),
            _ => None,
        };
        let Some(dish) = self.dish() else { return Vec::new() };
        let aim = match order {
            DishOrder::Move(west) => {
                let way = if west { i32::from(dish.width) } else { -i32::from(dish.width) };
                dish.drives = matches!(dish.moves, Moves::On | Moves::ToBest);
                if !dish.drives {
                    dish.gone += way;
                }
                Some(match dish.moves {
                    Moves::Steps => Aim::Motor(Motor::Steps(west, dish.width)),
                    Moves::Timed => Aim::DriveFor(west, UNIT * dish.width.into()),
                    Moves::On => Aim::Motor(Motor::Drive(west)),
                    Moves::ToBest => Aim::ToBest(west),
                })
            }
            DishOrder::Stop => {
                dish.drives = false;
                Some(Aim::Motor(Motor::Stop))
            }
            DishOrder::Turn => {
                (dish.gone, dish.drives) = (0, false);
                Some(Aim::Motor(Motor::Turn(dish.number)))
            }
            DishOrder::Tell(motor) => {
                if matches!(motor, Motor::Turn(_)) {
                    (dish.gone, dish.drives) = (0, false);
                }
                Some(Aim::Motor(motor))
            }
            DishOrder::Store if taken.is_some() => {
                let name = taken.unwrap_or_default();
                let text = self.text("dish.taken").replace("%s", &name);
                return self.ask(&text, false, Order::Dish(DishOrder::StoreNow));
            }
            DishOrder::Store | DishOrder::StoreNow => {
                dish.gone = 0;
                Some(Aim::Motor(Motor::Store(dish.number)))
            }
            DishOrder::Name => {
                dish.name = Some("...".to_owned());
                Some(Aim::Name)
            }
            DishOrder::Number(up) => {
                dish.number = if up { dish.number.saturating_add(1) } else { dish.number.max(2) - 1 };
                None
            }
            DishOrder::Width(up) => {
                dish.width = if up { (dish.width + 1).min(127) } else { dish.width.max(2) - 1 };
                None
            }
            DishOrder::Moves => {
                let at = Moves::ALL.iter().position(|(moves, _)| *moves == dish.moves).unwrap_or(0);
                dish.moves = Moves::ALL[(at + 1) % Moves::ALL.len()].0;
                None
            }
        };
        let mut effects = self.update_scan_window();
        effects.extend(aim.map(|aim| Effect::Scan(ScanOrder::Aim(aim))));
        effects
    }

    /// Another satellite that has the number the viewer has gone to.
    fn satellite_with_number(&self) -> Option<String> {
        let dish = self.scanning.as_ref()?.dish.as_ref().filter(|dish| dish.number != dish.own)?;
        let setup = self.setup.as_ref()?;
        let mut all = setup.tuners.list.iter().flat_map(|tuner| &tuner.config.satellites);
        let (position, _) = all.find(|(_, satellite)| satellite.configured && satellite.motor == dish.number)?;
        let known = setup.satellites().find(|source| source.position == *position);
        Some(known.map_or_else(|| position.to_string(), |source| source.name.clone()))
    }
}
