use crate::support::program::Program;

#[test]
fn a_float_rounds_to_places_by_the_digits_that_it_prints() {
    for (value, places, rounded) in [
        ("2.675", 2, "2.68"),
        ("-2.675", 2, "-2.68"),
        ("2.5", 0, "3.0"),
        ("-2.5", 0, "-3.0"),
        ("1.005", 2, "1.01"),
        ("3.14159", 2, "3.14"),
        ("9.999", 2, "10.0"),
        ("-0.004", 2, "0.0"),
        ("0.0000001", 3, "0.0"),
        ("1.25", 5, "1.25"),
        ("1.25", 99, "1.25"),
        ("3.0", 1, "3.0"),
        ("12345678.125", 2, "12345678.13"),
    ] {
        let source = format!("let x: float = {value}\necho x->round({places})\n");
        Program::new(&source).prints(rounded);
    }
    // Without places it gives an int, as before.
    Program::new("echo 2.5->round()\necho -2.5->round()\n").prints("3\n-3");
}

#[test]
fn places_below_zero_are_refused_where_written_and_caught_from_data() {
    let refused = Program::new("echo 2.5->round(-1)\n").invoke("check", &[], 1);
    assert_eq!(refused["code"], "KS_ARGUMENT", "{refused}");
    // No int is no number of places, written out or from data. It did round to
    // a whole number without a word.
    for places in ["\"2\"", "2.0", "true", "null"] {
        let source = format!("echo 2.567->round({places})\n");
        let refused = Program::new(&source).invoke("check", &[], 1);
        assert_eq!(refused["code"], "KS_ARGUMENT", "{places}: {refused}");
    }
    for places in ["\"2\"", "2.0", "true", "null", "[1]"] {
        let source = format!("let x: any = {places}\necho 2.567->round(x)\n");
        Program::new(&source).stops("KS_ARGUMENT");
    }
    Program::new("let s = \"2\"\necho 2.567->round(s)\n").stops("KS_ARGUMENT");
    Program::new("var n = 0 - 1\necho 2.5->round(n) catch Math => 0.0\n").prints("0.0");
}
