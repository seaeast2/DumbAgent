use super::*;
use crate::repair::witness;

// Use the same literal assertions and diagnostic path as the repair engine.
fn repair(body: &str, actual: Value, pairs: &[(Value, Value)]) -> Option<String> {
    let cases = pairs
        .iter()
        .map(|(input, expected)| format!("assert.deepEqual(run({input}),{expected});"))
        .collect::<Vec<_>>();
    let facts = format!(
        "assertion: {}\nexpected: {}\nactual: {actual}",
        cases[0], pairs[0].1
    );
    witness::infer("record", body, &facts, &cases.join("\n")).map(|row| row.1)
}

#[test]
fn prefers_an_explicit_field_in_an_arithmetic_expression() {
    let examples = [
        (json!({"base":7,"custom":3,"n":4}), json!(12)),
        (json!({"base":2,"custom":0,"n":3}), json!(0)),
        (json!({"base":11,"n":5}), json!(55)),
    ];
    let expr = "(record.base || record.custom) * record.n";
    assert_eq!(
        repair(expr, json!(28), &examples).as_deref(),
        Some("(record.custom ?? record.base) * record.n")
    );
    // No example distinguishes a falsy override from a missing field.
    assert!(repair(expr, json!(28), &[examples[0].clone(), examples[2].clone()]).is_none());
    assert!(repair(expr, json!(29), &examples).is_none());
    assert!(
        repair(
            "(other.base || record.custom) * record.n",
            json!(28),
            &examples
        )
        .is_none()
    );
}

#[test]
fn bounds_a_difference_only_with_an_independent_in_range_case() {
    let pairs = [
        (json!({"credit":1,"debit":8}), json!(0)),
        (json!({"credit":12,"debit":2}), json!(10)),
    ];
    let expr = "record.credit - record.debit";
    assert_eq!(
        repair(expr, json!(-7), &pairs).as_deref(),
        Some("Math.max(0, record.credit - record.debit)")
    );
    assert_eq!(
        repair(
            expr,
            json!(10),
            &[
                (pairs[1].0.clone(), json!(0)),
                (pairs[0].0.clone(), json!(-7))
            ]
        )
        .as_deref(),
        Some("Math.min(0, record.credit - record.debit)")
    );
    for row in [
        (json!({"credit":0,"debit":0}), json!(0)),
        (json!({"credit":2,"debit":4}), json!(-2)),
        (json!({"credit":"5","debit":1}), json!(4)),
        (
            json!({"credit":9007199254740992u64,"debit":1}),
            json!(9007199254740991u64),
        ),
    ] {
        assert!(repair(expr, json!(-7), &[pairs[0].clone(), row]).is_none());
    }
}

#[test]
fn position_offset_needs_a_hit_and_an_absent_value() {
    let expr = "record.entries.lastIndexOf(record.needle)";
    let cases = [
        (json!({"entries":["A","A","B"],"needle":"A"}), json!(2)),
        (json!({"entries":["Y"],"needle":"X"}), json!(0)),
    ];
    assert_eq!(
        repair(expr, json!(1), &cases).as_deref(),
        Some("record.entries.lastIndexOf(record.needle) + 1")
    );
    for input in [
        json!({"entries":[["X"]],"needle":"Y"}),
        json!({"entries":[1,"X"],"needle":"Y"}),
        json!({"entries":["Y"],"needle":"Y"}),
        json!({"entries":["Y"],"needle":"X","extra":[3]}),
    ] {
        assert!(repair(expr, json!(1), &[cases[0].clone(), (input, json!(0))]).is_none());
    }
    assert!(repair(expr, json!(0), &cases).is_none());
    assert!(repair("record.entries.indexOf(record.needle)", json!(1), &cases).is_none());
}

#[test]
fn distinguishes_presence_from_truth_in_record_filters() {
    let expr = "record.filter(item => !item.valid)";
    let input = json!([{"valid":false},{"id":2},{"valid":true},{"valid":null}]);
    let before = json!([{"valid":false},{"id":2},{"valid":null}]);
    let cases = [
        (input.clone(), json!([{"id":2},{"valid":null}])),
        (json!([]), json!([])),
    ];
    assert_eq!(
        repair(expr, before.clone(), &cases).as_deref(),
        Some("record.filter(item => item.valid == null)")
    );
    assert!(
        repair(
            expr,
            before,
            &[(input, json!([{"id":2}])), (json!([]), json!([]))]
        )
        .is_none()
    );
    assert!(!supported_callback(
        "record",
        "record.filter(row => !external.valid)"
    ));
    assert!(!supported_callback(
        "record",
        "record.filter(row => row.valid())"
    ));
    assert!(!supported_callback(
        "record",
        "record.filter(row => !row.constructor)"
    ));
}

#[test]
fn keeps_zero_and_empty_text_when_presence_is_requested() {
    let input = json!([{"v":""},{"v":0},{},{"v":"yes"}]);
    let expected = json!([{"v":""},{"v":0},{"v":"yes"}]);
    let examples = [(input, expected), (json!([]), json!([]))];
    assert_eq!(
        repair("record.filter(r => r.v)", json!([{"v":"yes"}]), &examples).as_deref(),
        Some("record.filter(r => r.v != null)")
    );
    for bad in [
        "record.filter(r => r.v == undefined)",
        "record.filter(async r => !r.v)",
        "record.filter(r => r.v == null || f())",
        "record.filter(r => external.v != null)",
        "record.filter(r => r?.v != null)",
        "record.filter(r => r.v == null, extra())",
    ] {
        assert!(!supported_callback("record", bad), "{bad}");
    }
}

#[test]
fn verifies_utf16_direction_and_empty_fallback() {
    let first = r#"assert.deepEqual(run("X🪐"),"🪐");"#;
    let tests = format!("{first}\nassert.deepEqual(run(\"pq\"),\"q\");");
    let check = |body: &str, actual: &str| {
        witness::infer(
            "record",
            body,
            &format!("assertion: {first}\nexpected: '🪐'\nactual: {actual}"),
            &tests,
        )
        .map(|row| row.1)
    };
    assert_eq!(
        check("record.slice(-1)", r#"'\ude90'"#).as_deref(),
        Some("Array.from(record).at(-1) ?? ''")
    );
    assert!(check("record.slice(0, 1)", r#"'\ude90'"#).is_none());
    for bad in [r#"'\ud83e'"#, r#"'\\ude90'"#, r#"'\ud83e\ude90'"#, "'?'"] {
        assert!(check("record.slice(-1)", bad).is_none());
    }
}

#[test]
fn corroborates_lone_surrogates_without_lossy_conversion() {
    let body = "record.slice(0, 1)";
    let first = r#"assert.deepEqual(run("🦦xx"),"🦦");"#;
    let cases =
        format!("{first}\nassert.deepEqual(run(\"\"),\"\");\nassert.deepEqual(run(\"go\"),\"g\");");
    let check = |actual: &str, tests: &str| {
        witness::infer(
            "record",
            body,
            &format!("assertion: {first}\nexpected: '🦦'\nactual: {actual}"),
            tests,
        )
        .map(|row| row.1)
    };
    assert_eq!(
        check(r#"'\ud83e'"#, &cases).as_deref(),
        Some("Array.from(record)[0] ?? ''")
    );
    assert!(check(r#"'\ud83d'"#, &cases).is_none());
    assert!(check("'�'", &cases).is_none());
    assert!(check(r#"'\ud83e'"#, first).is_none());
    assert!(
        check(
            r#"'\ud83e'"#,
            &format!("{cases}\nassert.deepEqual(run(\"z\"),\"w\");")
        )
        .is_none()
    );
}
