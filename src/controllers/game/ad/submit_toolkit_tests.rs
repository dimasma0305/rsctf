use super::{is_plausible_flag, AdBatchSubmitModel, AdBatchSubmitResultModel, AdSubmitResultModel};

#[test]
fn toolkit_example_body_passes_backend_flag_grammar_and_unknown_response_contract() {
    // This is the JSON used by both the rendered curl command and its Copy button.
    let request: AdBatchSubmitModel = serde_json::from_str(include_str!(
        "../../../../web/src/utils/adSubmissionExamples.json"
    ))
    .unwrap();
    assert_eq!(request.flags.len(), 2);
    for flag in &request.flags {
        crate::utils::flag_policy::validate_ad(flag).unwrap();
        assert!(is_plausible_flag(flag));
    }
    let response = AdBatchSubmitResultModel {
        accepted_count: 0,
        results: request
            .flags
            .iter()
            .map(|flag| AdSubmitResultModel {
                flag: flag.clone(),
                status: "wrong".into(),
                flag_planted_at_round: None,
                message: None,
            })
            .collect(),
    };
    let json = serde_json::to_value(response).unwrap();
    assert_eq!(json["acceptedCount"], 0);
    for (result, flag) in json["results"]
        .as_array()
        .unwrap()
        .iter()
        .zip(request.flags)
    {
        assert_eq!(
            result,
            &serde_json::json!({
                "flag": flag, "status": "wrong", "flagPlantedAtRound": null, "message": null
            })
        );
    }
}
