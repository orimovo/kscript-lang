//! Money of every currency in use, in the VM and in built programs.
use crate::support::program::{Program, rejects};

#[test]
fn each_currency_keeps_its_own_decimals() {
    Program::new(
        r#"let price: money = "TRY12.50"
echo price
echo HUF1200.50 + HUF0.50
echo ISK500
echo KWD1.250
echo UGX9.currency
echo IQD1.005.amount
fn shown(sums: list<money>): string => sums->map(fn(m) => "{m}")->join(" ")
echo shown([VES1, LSL2.5, SVC3, BGN4, XCG5, XAU6])"#,
    )
    .prints("TRY12.50\nHUF1201.00\nISK500\nKWD1.250\nUGX\n1.005\nVES1.00 LSL2.50 SVC3.00 BGN4.00 XCG5.00 XAU6");
}

#[test]
fn other_codes_and_finer_amounts_are_refused() {
    rejects("let a: money = \"ZZZ1\"", "KS_CURRENCY", "\"ZZZ1\"");
    // For tests and "no currency", which nobody can pay with.
    for code in ["XXX", "XTS"] {
        let program = Program::new(&format!("fn t(s: string): money => s\necho t('{code}1')"));
        program.stops("KS_CURRENCY");
    }
    rejects("echo ISK1.5", "KS_MONEY_PRECISION", "ISK1.5");
}

#[test]
fn a_name_that_is_no_currency_stays_a_name() {
    Program::new("let MAX1 = 1\nlet SHA1 = 2\nlet UTF8 = 3\necho MAX1 + SHA1 + UTF8").prints("6");
}
