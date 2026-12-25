//! What a strategy orders, and what it reads of its account, worked out by hand (LANGUAGE.md §11;
//! BUILTINS.md §14 and §15).

use core::fmt::Write as _;

use chartscript_vm::{
    Account, Amount, Bars, Effect, Entry, InputValue, Machine, Pass, Settings, Side,
    StrategyOptions, Value,
};

use crate::runs::program_with;

/// A strategy with `code` from line 3 on, and the options `header`.
fn strategy(header: &str, code: &str) -> String {
    format!("chartscript 1\nstrategy \"t\"{header}\n{code}\n")
}

fn machine_with(source: &str, settings: &Settings) -> Machine {
    Machine::new(program_with(source, settings))
}

/// Runs `machine` on its next bar, which opens at 2 and has this close.
fn run(machine: &mut Machine, close: f64, pass: Pass) {
    let rows = machine.closed_bars().strict_add(1);
    let bars = Bars {
        open: &vec![2.0; rows],
        close: &vec![close; rows],
        ..Bars::default()
    };
    machine.run(&bars, pass).unwrap();
}

/// `amount` as a script writes it.
fn amount(given: Amount) -> String {
    match given {
        Amount::Number(number) if number.is_nan() => String::from("na"),
        Amount::Number(number) => number.to_string(),
        Amount::Fraction(fraction) => format!("{}%", fraction * 100.0),
        Amount::Risk(times) => format!("{times}R"),
        _ => panic!("an amount the tests don't know"),
    }
}

/// `entry`, with only what the script gives.
fn entry_of(entry: &Entry) -> String {
    let mut out = format!("enter {:?} size {}", entry.side, amount(entry.size));
    for (name, given) in [
        ("stop", entry.stop.map(amount)),
        ("take", entry.take.map(amount)),
        (
            "stop_price",
            entry.stop_price.map(|price| price.to_string()),
        ),
        (
            "take_price",
            entry.take_price.map(|price| price.to_string()),
        ),
        ("trail", entry.trail.map(amount)),
        ("limit", entry.limit.map(|price| price.to_string())),
    ] {
        if let Some(found) = given {
            write!(out, " {name} {found}").unwrap();
        }
    }
    out
}

/// What the last run of `machine` fired.
fn fired(machine: &Machine) -> Vec<String> {
    let effects = machine.fired().map(|found| match found.effect {
        Effect::Alert { message } => message.to_owned(),
        Effect::Enter(entry) => entry_of(&entry),
        Effect::Exit { side, size } => format!("exit {side:?} size {}", amount(size)),
        Effect::Cancel => String::from("cancel"),
        _ => panic!("an effect the tests don't know"),
    });
    effects.collect()
}

/// What `call` orders on a bar that closes at 3.
fn ordered(call: &str) -> String {
    let source = strategy(
        "",
        &format!("input reward = 3R from 1R to 10R \"Target\"\nwhen true {{ {call} }}"),
    );
    let mut machine = machine_with(&source, &Settings::new());
    run(&mut machine, 3.0, Pass::Close);
    let found = fired(&machine);
    assert_eq!(found.len(), 1, "{call}");
    found[0].clone()
}

// BUILTINS.md §14: each argument, in any order, with the unit its type says.
#[test]
fn an_order_has_what_the_script_gives() {
    for (call, expected) in [
        ("enter(long, size: 25%)", "enter Long size 25%"),
        ("enter(short, size: close / 2)", "enter Short size 1.5"),
        (
            "enter(long, size: 25% / 2, stop: close * 2, take: 3R)",
            "enter Long size 12.5% stop 6 take 3R",
        ),
        (
            "enter(long, take: reward, stop: 2%, size: 1)",
            "enter Long size 1 stop 2% take 3R",
        ),
        (
            "enter(long, size: 1, limit: 9, trail: 1R, stop_price: 8, take_price: 12)",
            "enter Long size 1 stop_price 8 take_price 12 trail 1R limit 9",
        ),
        (
            "enter(if close > open then long else short, size: 1, trail: 5%)",
            "enter Long size 1 trail 5%",
        ),
        // `na` is the same as leaving it out.
        (
            "enter(long, size: 1, stop: na, limit: if close > 9 then 1 else na)",
            "enter Long size 1",
        ),
        ("enter(long, size: na + close)", "enter Long size na"),
        ("enter(long, size: (25%))", "enter Long size 25%"),
        ("exit(long)", "exit Long size 100%"),
        ("exit(long, 50%)", "exit Long size 50%"),
        ("exit(short, size: 50%)", "exit Short size 50%"),
        ("exit(all, size: 2)", "exit All size 2"),
        ("cancel()", "cancel"),
    ] {
        assert_eq!(ordered(call), expected, "{call}");
    }
}

// BUILTINS.md §14: `enter` with `flat` is no order, and it doesn't use up the bar.
#[test]
fn an_order_to_be_flat_is_none() {
    let source = strategy(
        "",
        "when true on every tick { enter(if close > 2 then long else position.side, size: 1) }",
    );
    let mut machine = machine_with(&source, &Settings::new());
    for (close, pass, expected) in [
        (1.0, Pass::Tick, None),
        (3.0, Pass::Tick, Some("enter Long size 1")),
        (3.0, Pass::Tick, None),
        (1.0, Pass::Close, None),
        (1.0, Pass::Close, None),
    ] {
        run(&mut machine, close, pass);
        assert_eq!(fired(&machine).first().map(String::as_str), expected);
    }
}

// ADR 0004: `long` is the side where a side is expected, also in a script with a `long` of its own.
#[test]
fn a_side_keeps_its_meaning() {
    let source = strategy(
        "",
        "let long = close\nwhen long > 1 {\nexit(long)\nenter(long, size: long)\n}",
    );
    let mut machine = machine_with(&source, &Settings::new());
    run(&mut machine, 3.0, Pass::Close);
    assert_eq!(
        fired(&machine),
        ["exit Long size 100%", "enter Long size 3"]
    );
}

// ADR 0020: a risk input's setting is in the order.
#[test]
fn a_risk_input_sets_the_target() {
    let source = strategy(
        "",
        "input reward = 3R from 1R to 10R \"Target\"\n\
         when true { enter(long, size: 1, stop: 1, take: reward) }",
    );
    let mut settings = Settings::new();
    settings.set("reward", InputValue::Number(4.5));
    let mut machine = machine_with(&source, &settings);
    run(&mut machine, 3.0, Pass::Close);
    assert_eq!(fired(&machine), ["enter Long size 1 stop 1 take 4.5R"]);
}

// LANGUAGE.md §8: an order fires at most once per bar, the first time it's reached, with the values it has
// there.
#[test]
fn an_order_fires_once_with_its_first_values() {
    let source = strategy(
        "",
        "when close > open on tick {
    for i in 1..=3 { enter(long, size: i) }
    exit(short, size: close)
}",
    );
    let mut machine = machine_with(&source, &Settings::new());
    run(&mut machine, 3.0, Pass::Tick);
    let expected = ["enter Long size 1", "exit Short size 3"];
    assert_eq!(fired(&machine), expected);
    run(&mut machine, 4.0, Pass::Tick);
    assert_eq!(fired(&machine), Vec::<String>::new(), "another tick");
    run(&mut machine, 5.0, Pass::Close);
    assert_eq!(fired(&machine), Vec::<String>::new(), "the final pass");
    run(&mut machine, 1.0, Pass::Close);
    run(&mut machine, 6.0, Pass::Close);
    assert_eq!(fired(&machine), ["enter Long size 1", "exit Short size 6"]);
}

// LANGUAGE.md §2: the header's options are constants, and one that's left out is the host's to pick.
#[test]
fn a_header_has_its_options() {
    let options_of = |header: &str| {
        let program = program_with(&strategy(header, "let x = 1"), &Settings::new());
        program.strategy()
    };
    let mut expected = StrategyOptions::default();
    assert_eq!(options_of(""), Some(expected));
    assert_eq!(options_of(" in pane"), Some(expected));
    expected.capital = Some(10_000.0);
    expected.fees = Some(0.0005);
    assert_eq!(
        options_of(" on chart, capital: 10_000, fees: 0.05%"),
        Some(expected)
    );
    expected.slippage = Some(0.001);
    expected.pyramiding = Some(3.0);
    assert_eq!(
        options_of(", pyramiding: 3, slippage: 0.1%, fees: 0.05%, capital: 10_000"),
        Some(expected)
    );
    let indicator = program_with("chartscript 1\nindicator \"t\"\n", &Settings::new());
    assert_eq!(indicator.strategy(), None);
}

/// What the names of `code` hold after each run of a strategy with these accounts, a bar each.
fn read_on(code: &str, accounts: &[Account]) -> Vec<Vec<String>> {
    let source = strategy(", capital: 500", code);
    let mut machine = machine_with(&source, &Settings::new());
    let mut found = Vec::new();
    for account in accounts {
        machine.set_account(*account);
        run(&mut machine, 1.0, Pass::Close);
        let values = machine.values(&source).map(|(_, value)| match value {
            Value::Number(number) if number.is_nan() => String::from("na"),
            Value::Number(number) => number.to_string(),
            Value::Side(side) => format!("{side:?}"),
            Value::Bool(holds) => holds.to_string(),
            Value::Color(_) | _ => panic!("a value the tests don't know"),
        });
        found.push(values.collect());
    }
    found
}

const LONG: Account = Account {
    side: Side::Long,
    size: 2.0,
    entry: 90.0,
    pnl: -5.0,
    equity: 495.0,
};

const SHORT: Account = Account {
    side: Side::Short,
    size: 1.0,
    entry: 80.0,
    pnl: 7.0,
    equity: 510.0,
};

// BUILTINS.md §15.
#[test]
fn a_strategy_reads_its_account() {
    let code = "\
fn risk(price) = position.size * (price - position.entry)
let side = position.side
let size = position.size
let entry = position.entry
let pnl = position.pnl
let whole = position
let copied = whole.pnl
let of_side = whole.side
let total = equity
let in_function = risk(100)";
    assert_eq!(
        read_on(code, &[Account::flat(500.0), LONG]),
        [
            ["Flat", "0", "na", "0", "0", "Flat", "500", "na"],
            ["Long", "2", "90", "-5", "-5", "Long", "495", "20"],
        ]
    );
}

// All of `position` is a value with registers of its own, so what's worked out after it overwrites none of it.
#[test]
fn the_whole_position_can_be_an_argument() {
    let code = "\
fn entry_and(p, a) = p.entry + a
fn of_both(p, q, a) = p.entry * 1_000 + q.size * 100 + q.pnl + a
let one = entry_and(position, equity + 1)
let two = of_both(position, position, equity + 1)";
    assert_eq!(
        read_on(code, &[LONG, SHORT]),
        [["586", "90691"], ["591", "80618"]]
    );
}

// LANGUAGE.md §5: any value has a history. Before the first bar it's the empty value.
#[test]
fn an_account_has_history() {
    let code = "\
fn before() = equity[1]
let side = position.side[1]
let size = position.size[1]
let closed = position[1].pnl
let whole = position[1]
let of_whole = whole.entry
let side_of_whole = whole.side
let total = equity[2]
let now = position[0].size
let in_function = before()";
    assert_eq!(
        read_on(code, &[LONG, SHORT, Account::flat(1.0)]),
        [
            ["Flat", "na", "na", "na", "Flat", "na", "2", "na"],
            ["Long", "2", "-5", "90", "Long", "na", "1", "495"],
            ["Short", "1", "7", "80", "Short", "495", "0", "510"],
        ]
    );
}

// ADR 0013: what a host gives that isn't a number is `na`.
#[test]
fn an_account_without_a_number_reads_as_na() {
    let broken = Account {
        side: Side::Long,
        size: f64::INFINITY,
        entry: f64::NEG_INFINITY,
        pnl: -f64::NAN,
        equity: f64::INFINITY,
    };
    let code = "let known = equity ?? position.size ?? position.entry ?? position.pnl ?? 7";
    assert_eq!(read_on(code, &[broken]), [["7"]]);
}

// The account before a host gives one, and after a restart.
#[test]
fn an_account_starts_with_the_capital() {
    let first = |header: &str| {
        let source = strategy(header, "let total = equity\nlet size = position.size");
        let mut machine = machine_with(&source, &Settings::new());
        let read = |running: &mut Machine| {
            run(running, 1.0, Pass::Close);
            let values = running
                .values(&source)
                .map(|(_, value)| format!("{value:?}"));
            values.collect::<Vec<_>>()
        };
        let before = read(&mut machine);
        machine.set_account(LONG);
        assert_eq!(read(&mut machine), ["Number(495.0)", "Number(2.0)"]);
        machine.restart();
        assert_eq!(read(&mut machine), before, "as new");
        before
    };
    assert_eq!(first(", capital: 250"), ["Number(250.0)", "Number(0.0)"]);
    assert_eq!(first(""), ["Number(NaN)", "Number(0.0)"]);
}
