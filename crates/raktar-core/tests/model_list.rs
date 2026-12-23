mod common;

use common::{TIME_1, assert_default_only, choice, entry, list, model, run, success};
use raktar_core::{
    AgentModel, AgentModelOptions, CHECK_CACHE_FEW_MODELS_BASE_MS, CHECK_CACHE_FEW_MODELS_MAX_MS,
    CHECK_CACHE_MANY_MODELS_MS, DEFAULT_MODEL_ID, DecisionState, MODEL_ID_MAX_CHARS,
    MODEL_LIST_MAX_ENTRIES, MODEL_NAME_MAX_CHARS, NO_CHECK_CACHE_MS, ProviderCheckResult,
    build_model_list, check_cache_lifetime_ms, client_model_choice, utf16_length,
};
use raktar_messages::{ProviderRecord, ProviderStatus, SignInStatus};

fn numbered_models(count: usize) -> Vec<AgentModel> {
    (0..count)
        .map(|index| model(&format!("m{index}"), &format!("Model {index}")))
        .collect()
}

fn model_record(count: usize, current: &str) -> ProviderRecord {
    let result = success("1.0.0", Some(list(numbered_models(count), Some(current))));
    run(DecisionState::default(), result, TIME_1, 1).1.record
}

#[test]
fn a8_b23_b24_b25_flat_models_keep_order_and_drop_duplicates_and_bad_ids() {
    let id_128 = "\u{1F600}".repeat(MODEL_ID_MAX_CHARS / 2);
    assert_eq!(utf16_length(&id_128), MODEL_ID_MAX_CHARS);
    let id_129 = format!("{id_128}a");
    assert_eq!(utf16_length(&id_129), MODEL_ID_MAX_CHARS + 1);
    let options = AgentModelOptions::Flat(vec![
        model("model-a", "  Alpha  "),
        model("model-b", "  Beta  "),
        model("model-a", "Duplicate"),
        model(" padded ", "Padded"),
        model("", "Empty"),
        model(&id_129, "Too long id"),
        model(&id_128, "Limit id"),
        model("model-c", ""),
    ]);
    let result = success("1.0.0", Some(choice(options, Some("model-b"))));
    let record = run(DecisionState::default(), result, TIME_1, 1).1.record;
    let ids: Vec<&str> = record.models.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, vec!["model-a", "model-b", id_128.as_str(), "model-c"]);
    let first = record.models.first().expect("first");
    assert_eq!(first.name, "Alpha");
    assert!(!first.default_flag);
    let current = record.models.get(1).expect("current");
    assert_eq!(current.name, "Beta");
    assert!(current.default_flag);
    assert_eq!(record.models.get(3).expect("blank name").name, "model-c");
}

#[test]
fn a8_b25_ids_drop_b42_outer_space_and_keep_u0085() {
    let options = AgentModelOptions::Flat(vec![
        model("tab-end\t", "Tab end"),
        model("\ttab-start", "Tab start"),
        model("nbsp-end\u{00A0}", "No-break end"),
        model("\u{00A0}nbsp-start", "No-break start"),
        model("bom-end\u{FEFF}", "BOM end"),
        model("\u{FEFF}bom-start", "BOM start"),
        model("next-line-end\u{0085}", "Next line end"),
        model("\u{0085}next-line-start", "Next line start"),
    ]);
    let current = "next-line-end\u{0085}";
    let result = success("1.0.0", Some(choice(options, Some(current))));
    let record = run(DecisionState::default(), result, TIME_1, 1).1.record;
    let ids: Vec<&str> = record.models.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, vec![current, "\u{0085}next-line-start"]);
    assert_eq!(
        record.models.first().expect("current").name,
        "Next line end"
    );
    assert!(record.models.first().expect("current").default_flag);
    assert!(!record.models.get(1).expect("kept").default_flag);
}

#[test]
fn a8_b26_names_trim_with_b42_and_a_blank_name_uses_the_id() {
    let padded = "\u{0009}\u{00A0}\u{FEFF}Padded\u{FEFF}\u{00A0}\u{0009}";
    let kept = "\u{0085}Kept\u{0085}";
    let blank = "\u{0009}\u{00A0}\u{FEFF}";
    let models = vec![
        model("padded", padded),
        model("kept", kept),
        model("blank", blank),
    ];
    let result = success("1.0.0", Some(list(models, Some("padded"))));
    let record = run(DecisionState::default(), result, TIME_1, 1).1.record;
    assert_eq!(record.models.first().expect("padded").name, "Padded");
    assert_eq!(record.models.get(1).expect("kept").name, kept);
    assert_eq!(record.models.get(2).expect("blank").name, "blank");
}

#[test]
fn a8_b26_names_cap_at_160_code_units() {
    let name_160 = "n".repeat(MODEL_NAME_MAX_CHARS);
    let name_161 = "n".repeat(MODEL_NAME_MAX_CHARS + 1);
    let padded_161 = format!("\t{}\u{FEFF}", "p".repeat(MODEL_NAME_MAX_CHARS + 1));
    assert_eq!(utf16_length(&name_160), MODEL_NAME_MAX_CHARS);
    assert_eq!(utf16_length(&name_161), MODEL_NAME_MAX_CHARS + 1);
    let models = vec![
        model("m160", &name_160),
        model("m161", &name_161),
        model("padded", &padded_161),
    ];
    let result = success("1.0.0", Some(list(models, Some("m160"))));
    let record = run(DecisionState::default(), result, TIME_1, 1).1.record;
    assert_eq!(record.models.first().expect("m160").name, name_160);
    let capped = record.models.get(1).expect("m161");
    assert_eq!(capped.name, name_160);
    assert_eq!(utf16_length(&capped.name), MODEL_NAME_MAX_CHARS);
    let capped_padded = record.models.get(2).expect("padded");
    assert_eq!(capped_padded.name, "p".repeat(MODEL_NAME_MAX_CHARS));
}

#[test]
fn a8_b26_name_cut_inside_two_code_unit_character_drops_it() {
    let astral = "\u{1F600}";
    let inside = format!("{}{astral}", "a".repeat(MODEL_NAME_MAX_CHARS - 1));
    assert_eq!(utf16_length(&inside), MODEL_NAME_MAX_CHARS + 1);
    let exactly = format!("{}{astral}", "a".repeat(MODEL_NAME_MAX_CHARS - 2));
    assert_eq!(utf16_length(&exactly), MODEL_NAME_MAX_CHARS);
    let after_pair = format!("{}{astral}b", "a".repeat(MODEL_NAME_MAX_CHARS - 2));
    assert_eq!(utf16_length(&after_pair), MODEL_NAME_MAX_CHARS + 1);
    let models = vec![
        model("inside", &inside),
        model("exactly", &exactly),
        model("after-pair", &after_pair),
    ];
    let result = success("1.0.0", Some(list(models, None)));
    let record = run(DecisionState::default(), result, TIME_1, 1).1.record;
    let inside_name = record.models.first().expect("inside");
    assert_eq!(inside_name.name, "a".repeat(MODEL_NAME_MAX_CHARS - 1));
    let exactly_name = record.models.get(1).expect("exactly");
    assert_eq!(exactly_name.name, exactly);
    let after_name = record.models.get(2).expect("after pair");
    assert_eq!(
        after_name.name,
        format!("{}{astral}", "a".repeat(MODEL_NAME_MAX_CHARS - 2))
    );
}

#[test]
fn a8_b23_grouped_models_keep_agent_order_and_current_flag() {
    let grouped = AgentModelOptions::Grouped(vec![
        vec![model("g1", "Group One"), model("g2", "Group Two")],
        vec![model("g3", "Group Three")],
    ]);
    let result = success("1.0.0", Some(choice(grouped, Some("g2"))));
    let (_, decision) = run(DecisionState::default(), result, TIME_1, 1);
    assert_eq!(
        decision.record.models,
        vec![
            entry("g1", "Group One", false),
            entry("g2", "Group Two", true),
            entry("g3", "Group Three", false),
        ]
    );
    let flat_list = Some(list(vec![model("x", "X"), model("y", "  Why ")], Some("x")));
    let record = run(
        DecisionState::default(),
        success("1.0.0", flat_list),
        TIME_1,
        1,
    )
    .1
    .record;
    assert_eq!(
        record.models,
        vec![entry("x", "X", true), entry("y", "Why", false)]
    );
}

#[test]
fn a9_b27_e6_cap_keeps_current_model_past_limit() {
    let models: Vec<AgentModel> = (0..300)
        .map(|index| model(&format!("m{index}"), &format!("Model {index}")))
        .collect();
    let current = models.last().expect("last").id.clone();
    let result = success("1.0.0", Some(list(models.clone(), Some(&current))));
    let record = run(DecisionState::default(), result, TIME_1, 1).1.record;
    assert_eq!(record.models.len(), MODEL_LIST_MAX_ENTRIES);
    assert_eq!(record.models.first().expect("first").id, "m0");
    let last = record.models.last().expect("last");
    assert_eq!(last.id, "m299");
    assert_eq!(last.name, "Model 299");
    assert!(last.default_flag);
    let before_last = MODEL_LIST_MAX_ENTRIES - 2;
    assert_eq!(
        record.models.get(before_last).expect("before last").id,
        "m254"
    );
    assert!(record.models.iter().all(|item| item.id != "m255"));
    assert_eq!(
        record
            .models
            .iter()
            .filter(|item| item.default_flag)
            .count(),
        1
    );
}

#[test]
fn a9_b27_e6_cap_keeps_exactly_256_models() {
    let record = model_record(MODEL_LIST_MAX_ENTRIES, "m10");
    assert_eq!(record.models.len(), MODEL_LIST_MAX_ENTRIES);
    assert_eq!(record.models.first().expect("first").id, "m0");
    let last = record.models.last().expect("last");
    assert_eq!(last.id, "m255");
    assert_eq!(last.name, "Model 255");
    assert!(!last.default_flag);
    assert!(record.models.get(10).expect("current").default_flag);
}

#[test]
fn a9_b27_e6_cap_truncates_257_models_with_current_inside_limit() {
    let record = model_record(MODEL_LIST_MAX_ENTRIES + 1, "m10");
    assert_eq!(record.models.len(), MODEL_LIST_MAX_ENTRIES);
    assert_eq!(record.models.first().expect("first").id, "m0");
    let last = record.models.last().expect("last");
    assert_eq!(last.id, "m255");
    assert!(record.models.iter().all(|item| item.id != "m256"));
    let current = record.models.get(10).expect("current");
    assert_eq!(current.id, "m10");
    assert!(current.default_flag);
}

#[test]
fn a10_b28_no_model_or_empty_list_gives_default_entry() {
    let inputs = [
        None,
        Some(list(Vec::new(), None)),
        Some(choice(AgentModelOptions::Flat(Vec::new()), None)),
    ];
    for models in inputs {
        let result = success("1.0.0", models);
        let record = run(DecisionState::default(), result, TIME_1, 1).1.record;
        assert_eq!(record.status, ProviderStatus::Ready);
        assert_default_only(&record.models);
        let chosen = client_model_choice(&record.models).expect("choice");
        assert_eq!(chosen.id, DEFAULT_MODEL_ID);
        assert!(chosen.default_flag);
    }
    let built = build_model_list(None, None);
    assert_default_only(&built);
}

#[test]
fn a10_b29_b39_e7_no_matching_current_keeps_earlier_flag_and_client_choice() {
    let earlier = ProviderRecord {
        status: ProviderStatus::Ready,
        found: true,
        version: Some("1.0.0".to_string()),
        sign_in_status: SignInStatus::Unknown,
        message: None,
        checked_at: TIME_1.to_string(),
        models: vec![entry("x", "Ex", true), entry("y", "Why", false)],
        permission_modes: Vec::new(),
    };
    let no_current = list(vec![model("x", "Ex"), model("y", "Why")], None);
    let built = build_model_list(Some(&no_current), Some(&earlier));
    assert_eq!(
        built,
        vec![entry("x", "Ex", true), entry("y", "Why", false)]
    );
    let unmatched = list(vec![model("x", "Ex"), model("y", "Why")], Some("missing"));
    let built = build_model_list(Some(&unmatched), Some(&earlier));
    assert_eq!(
        built,
        vec![entry("x", "Ex", true), entry("y", "Why", false)]
    );
    let normal = list(vec![model("x", "Ex"), model("y", "Why")], Some("y"));
    let built = build_model_list(Some(&normal), Some(&earlier));
    assert_eq!(
        built,
        vec![entry("x", "Ex", false), entry("y", "Why", true)]
    );
    assert_eq!(client_model_choice(&built).expect("chosen").id, "y");
    let plain = list(vec![model("x", "Ex"), model("y", "Why")], None);
    let built = build_model_list(Some(&plain), None);
    assert_eq!(
        built,
        vec![entry("x", "Ex", false), entry("y", "Why", false)]
    );
    assert_eq!(client_model_choice(&built).expect("first").id, "x");
    assert_eq!(client_model_choice(&[]), None);
    let result = success("1.0.0", Some(plain));
    let record = run(DecisionState::default(), result, TIME_1, 1).1.record;
    assert_eq!(
        client_model_choice(&record.models).expect("fallback").id,
        "x"
    );
}

#[test]
fn a10_b29_b25_dropped_current_id_counts_as_no_match() {
    let earlier = ProviderRecord {
        status: ProviderStatus::Ready,
        found: true,
        version: Some("1.0.0".to_string()),
        sign_in_status: SignInStatus::Unknown,
        message: None,
        checked_at: TIME_1.to_string(),
        models: vec![entry("x", "Ex", false), entry("y", "Why", true)],
        permission_modes: Vec::new(),
    };
    let dropped = list(vec![model("x", "Ex"), model("y", "Why")], Some("x\t"));
    let built = build_model_list(Some(&dropped), Some(&earlier));
    assert_eq!(
        built,
        vec![entry("x", "Ex", false), entry("y", "Why", true)]
    );
    assert_eq!(client_model_choice(&built).expect("choice").id, "y");
}

#[test]
fn a10_b29_b39_e7_earlier_default_past_limit_has_no_flag() {
    let models: Vec<AgentModel> = (0..=MODEL_LIST_MAX_ENTRIES)
        .map(|index| model(&format!("m{index}"), &format!("Model {index}")))
        .collect();
    let past = format!("m{MODEL_LIST_MAX_ENTRIES}");
    let earlier = ProviderRecord {
        status: ProviderStatus::Ready,
        found: true,
        version: Some("1.0.0".to_string()),
        sign_in_status: SignInStatus::Unknown,
        message: None,
        checked_at: TIME_1.to_string(),
        models: vec![entry(&past, "Past", true)],
        permission_modes: Vec::new(),
    };
    let current_list = list(models, None);
    let built = build_model_list(Some(&current_list), Some(&earlier));
    assert_eq!(built.len(), MODEL_LIST_MAX_ENTRIES);
    assert!(built.iter().all(|item| item.id != past));
    assert!(built.iter().all(|item| !item.default_flag));
    assert_eq!(client_model_choice(&built).expect("first").id, "m0");
}

#[test]
fn a11_b33_cache_lifetime_for_many_models_is_fifteen_minutes() {
    assert_eq!(CHECK_CACHE_MANY_MODELS_MS, 900_000);
    assert_eq!(CHECK_CACHE_FEW_MODELS_BASE_MS, 30_000);
    assert_eq!(CHECK_CACHE_FEW_MODELS_MAX_MS, 300_000);
    let models = Some(list(vec![model("a", "A"), model("b", "B")], Some("a")));
    let many = success("1.0.0", models);
    let earlier_cases = [
        NO_CHECK_CACHE_MS,
        CHECK_CACHE_FEW_MODELS_BASE_MS,
        CHECK_CACHE_FEW_MODELS_MAX_MS,
        CHECK_CACHE_MANY_MODELS_MS,
    ];
    for earlier in earlier_cases {
        assert_eq!(
            check_cache_lifetime_ms(&many, earlier),
            CHECK_CACHE_MANY_MODELS_MS
        );
    }
    let uncached = [
        ProviderCheckResult::CheckFailed,
        ProviderCheckResult::Timeout,
        ProviderCheckResult::SignInRequired {
            methods: Vec::new(),
        },
        ProviderCheckResult::Disabled,
        ProviderCheckResult::NotConfigured,
        ProviderCheckResult::NotFound,
        ProviderCheckResult::DetectionError {
            message: "cause".to_string(),
        },
    ];
    for result in uncached {
        assert_eq!(
            check_cache_lifetime_ms(&result, CHECK_CACHE_FEW_MODELS_MAX_MS),
            NO_CHECK_CACHE_MS
        );
    }
}

#[test]
fn a11_b33_cache_lifetime_doubles_short_cache_to_five_minutes() {
    let zero = success("1.0.0", None);
    let one = success(
        "1.0.0",
        Some(list(vec![model("only", "Only")], Some("only"))),
    );
    let empty = success("1.0.0", Some(list(Vec::new(), None)));
    let base = CHECK_CACHE_FEW_MODELS_BASE_MS;
    let max = CHECK_CACHE_FEW_MODELS_MAX_MS;
    let steps = [
        (NO_CHECK_CACHE_MS, base),
        (base, base * 2),
        (base * 2, base * 4),
        (base * 4, base * 8),
        (base * 8, max),
        (max, max),
        (CHECK_CACHE_MANY_MODELS_MS, base),
    ];
    for result in [&zero, &one, &empty] {
        for (earlier, expected) in steps {
            assert_eq!(check_cache_lifetime_ms(result, earlier), expected);
        }
    }
}
