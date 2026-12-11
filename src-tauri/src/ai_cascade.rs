use crate::ai_batch::{BatchContactItem, BatchItemResult, call_provider_batch_unified};
use crate::ai_provider::{InferenceProvider, ProviderError};
use crate::ai_runs::UnifiedResult;
use crate::ai_subq::{
    CascadeAction, CascadeJudgment, FieldProfile, PlaceCandidates, SNAP_CONTACT_BATCH, SpendPolicy,
    SubqClient, apply_unique_place_answers, build_batched_gap_questions,
    build_batched_pass1_questions, build_batched_subcategory_questions,
    category_needs_gap_followup, category_needs_subcategory_followup, clear_weak_subcategory,
    compact_snap_fields_with_profile, decide_cascade_action, extract_place_candidates,
    is_high_value_contact, judgment_to_unified, optional_subcategory_answer,
    parse_projected_cascade_judgment, project_contact_answers, sanitize_subcategory_for_category,
    synthesize_policy_answers, taxonomy_state_blob_filtered,
};
use futures::{StreamExt, stream};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

const SUBQ_BATCH_CONCURRENCY: usize = 8;
const GENERATIVE_BATCH_SIZE: usize = 4;
#[allow(dead_code)]
const GENERATIVE_PARALLEL: usize = 2;
pub(crate) const CATEGORY_RULES: &str = "An association, committee, volunteer group, blood-donor group, Misericordia, sports club or cultural association is `associazioni` even when its activity is health, cultural, sporting or religious. `Società Storica` and `Deputazione` are `cultura`; a foundation or institution whose purpose is culture is `cultura`; a club or association of people is `associazioni`. `Accademia di Belle Arti` and conservatorio are `istruzione`. Unitalsi and Caritas are `entireligiosi`, not `associazioni`. A foundation is `associazioni` unless it is explicitly a cultural foundation (museum, theatre, library); `Fondazione Comunitaria` is not cultural. Choose `cultura` only for museums, theatres, libraries, cinemas, cultural centres and cultural foundations. Choose `sanita` only for hospitals, ASL/ASST, clinics and health bodies. Choose `entireligiosi` for parishes, churches, dioceses, religious orders, Unitalsi and Caritas. Salesiani, Frati Minori, Domenicani and Agostiniani are `entireligiosi`, even when they run schools. Unione dei Comuni and Comunità Montana are `pubblicaamministrazione`. Choose `istruzione` for schools, universities, training bodies and school offices (including Ufficio scolastico territoriale), not for generic associations.";
pub(crate) const SUBCATEGORY_RULES: &str = "Use `Circolo ricreativo / ARCI` only for casa del popolo, circolo ARCI, centro sociale and circolo ricreativo; an association with `Culturale` in its name is `Culturale`, never `Circolo ricreativo / ARCI`; `ARCI` alone is `Circolo ricreativo / ARCI`. Use `Università / alta formazione` for accademie di belle arti, conservatori and università; use `Altro ente formativo` only for generic training bodies. `Scuola media` is `Secondaria di primo grado`; `liceo`, `istituto tecnico` and `istituto professionale` are `Secondaria di secondo grado`. Use `Parrocchia` for a parish church or parish territory; use `Chiesa` for a non-parochial church or monastery; `Altro ente religioso` only when no specific religious order or church type fits. Use `AVIS`, `Unitalsi` and `Caritas` when the name contains those organizations. `Unione dei Comuni` and `Autorità Portuale` are `Consorzio / Ente pubblico`.";

fn mixed_batch(items: &[BatchContactItem]) -> Vec<BatchContactItem> {
    let mut ordered = items.to_vec();
    let seed = items.iter().fold(0xcbf2_9ce4_8422_2325_u64, |acc, item| {
        item.id.bytes().fold(acc, |acc, byte| {
            (acc ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
        })
    });
    let mut state = seed | 1;
    for index in (1..ordered.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let swap = (state as usize) % (index + 1);
        ordered.swap(index, swap);
    }
    ordered
}

struct SnapPass {
    item: BatchContactItem,
    places: PlaceCandidates,
    judgment: CascadeJudgment,
    action: CascadeAction,
    rtt_ms: f64,
}

enum SnapOutcome {
    Ready(Box<SnapPass>),
    Escalate {
        item: BatchContactItem,
        trace: Value,
        rtt_ms: Option<f64>,
    },
    Fatal(ProviderError),
}

fn client_rtt_ms(response: &Value) -> Option<f64> {
    response.get("_client_rtt_ms").and_then(Value::as_f64)
}

fn merge_usage_into(total: &mut Map<String, Value>, response: &Value) {
    let Some(usage) = response.get("usage") else {
        return;
    };
    let input = usage
        .get("input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output = usage
        .get("output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let prev_in = total
        .get("input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let prev_out = total
        .get("output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let prev_calls = total.get("calls").and_then(Value::as_u64).unwrap_or(0);
    total.insert("input_tokens".to_owned(), json!(prev_in + input));
    total.insert("output_tokens".to_owned(), json!(prev_out + output));
    total.insert("calls".to_owned(), json!(prev_calls + 1));
}

fn escalate_trace(item: &BatchContactItem, rtt_ms: Option<f64>, extra: Value) -> Value {
    let mut trace = json!({
        "contact_id": item.id,
        "provider": crate::ai_subq::SUBQ_PROVIDER_ID,
        "action": "escalate",
        "rtt_ms": rtt_ms,
    });
    if let (Some(object), Some(extra_object)) = (trace.as_object_mut(), extra.as_object()) {
        for (key, value) in extra_object {
            object.insert(key.clone(), value.clone());
        }
    }
    trace
}

fn judgment_trace(item_id: &str, pass: &SnapPass) -> Value {
    json!({
        "contact_id": item_id,
        "provider": crate::ai_subq::SUBQ_PROVIDER_ID,
        "action": format!("{:?}", pass.action).to_ascii_lowercase(),
        "rtt_ms": pass.rtt_ms,
        "disposition": pass.judgment.disposition.choice,
        "disposition_confidence": pass.judgment.disposition.confidence,
        "category": pass.judgment.category.choice,
        "category_confidence": pass.judgment.category.confidence,
        "subcategory": pass.judgment.subcategory.choice,
        "subcategory_confidence": pass.judgment.subcategory.confidence,
        "needs_taxonomy_gap": pass.judgment.needs_taxonomy_gap.noul,
        "municipality": pass.judgment.municipality.as_ref().map(|answer| &answer.choice),
        "admin_area": pass.judgment.province.as_ref().map(|answer| &answer.choice),
        "region": pass.judgment.region.as_ref().map(|answer| &answer.choice),
    })
}

fn contact_email(item: &BatchContactItem) -> String {
    let fields = compact_snap_fields_with_profile(&item.source_context, FieldProfile::Slim);
    fields
        .get("Email")
        .or_else(|| fields.get("PEC"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

fn build_batch_state(
    chunk: &[BatchContactItem],
    taxonomy: &[(String, Vec<String>)],
    display_names: &HashMap<(String, Option<String>, String), String>,
    subcategory_categories: Option<&[String]>,
    include_all_subcategories: bool,
    profiles: &[FieldProfile],
    rules: Option<&str>,
) -> Value {
    let contacts = chunk
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let profile = profiles.get(index).copied().unwrap_or(FieldProfile::Slim);
            let mut entry = json!({
                "contact_id": item.id,
                "country": item.country,
                "fields": compact_snap_fields_with_profile(&item.source_context, profile),
            });
            if !item.previous_errors.is_empty() {
                entry
                    .as_object_mut()
                    .expect("object")
                    .insert("previous_errors".to_owned(), json!(item.previous_errors));
            }
            entry
        })
        .collect::<Vec<_>>();
    let mut state = json!({
        "taxonomy": taxonomy_state_blob_filtered(
            taxonomy,
            display_names,
            subcategory_categories,
            include_all_subcategories,
        ),
        "contacts": contacts,
    });
    if let Some(rules) = rules
        && let Some(object) = state.as_object_mut()
    {
        object.insert("rules".to_owned(), json!(rules));
    }
    state
}

async fn run_snap_contact_batch(
    subq: &SubqClient,
    chunk: Vec<BatchContactItem>,
    taxonomy: &[(String, Vec<String>)],
    display_names: &HashMap<(String, Option<String>, String), String>,
    policy: SpendPolicy,
) -> (Vec<SnapOutcome>, Map<String, Value>) {
    let mut usage_total = Map::new();
    let high_value = chunk
        .iter()
        .map(|item| {
            let email = contact_email(item);
            is_high_value_contact(&email, &item.source_context)
        })
        .collect::<Vec<_>>();
    let places = chunk
        .iter()
        .map(|item| extract_place_candidates(&item.source_context, &item.country))
        .collect::<Vec<_>>();
    let pass1_profiles = high_value
        .iter()
        .map(|valuable| {
            if *valuable {
                FieldProfile::Full
            } else {
                FieldProfile::Slim
            }
        })
        .collect::<Vec<_>>();
    let state = build_batch_state(
        &chunk,
        taxonomy,
        display_names,
        Some(&[]),
        false,
        &pass1_profiles,
        Some(CATEGORY_RULES),
    );
    let questions = build_batched_pass1_questions(chunk.len(), taxonomy, display_names, &places);

    let pass1 = match subq.system_one(state.clone(), questions).await {
        Ok(response) => response,
        Err(error) => {
            return (
                chunk
                    .into_iter()
                    .map(|_| SnapOutcome::Fatal(error.clone()))
                    .collect(),
                usage_total,
            );
        }
    };
    merge_usage_into(&mut usage_total, &pass1);
    let rtt_ms = client_rtt_ms(&pass1).unwrap_or(0.0);
    let answers = pass1.get("answers").cloned().unwrap_or(json!({}));

    let mut draft: Vec<(
        BatchContactItem,
        PlaceCandidates,
        Result<CascadeJudgment, String>,
    )> = Vec::with_capacity(chunk.len());
    for (index, item) in chunk.into_iter().enumerate() {
        let projected = project_contact_answers(&answers, index);
        let parsed = parse_projected_cascade_judgment(projected, pass1.clone())
            .map_err(|error| error.message)
            .map(|mut judgment| {
                apply_unique_place_answers(&mut judgment, &places[index]);
                judgment
            });
        draft.push((item, places[index].clone(), parsed));
    }

    let gap_indices = draft
        .iter()
        .enumerate()
        .filter_map(|(index, (_, _, parsed))| {
            parsed
                .as_ref()
                .ok()
                .and_then(|judgment| category_needs_gap_followup(judgment, policy).then_some(index))
        })
        .collect::<Vec<_>>();

    if !gap_indices.is_empty() {
        let gap_items = gap_indices
            .iter()
            .map(|index| draft[*index].0.clone())
            .collect::<Vec<_>>();
        let gap_profiles = gap_indices
            .iter()
            .map(|index| pass1_profiles[*index])
            .collect::<Vec<_>>();
        let gap_state = build_batch_state(
            &gap_items,
            taxonomy,
            display_names,
            Some(&[]),
            false,
            &gap_profiles,
            None,
        );
        let local_indices = (0..gap_indices.len()).collect::<Vec<_>>();
        let gap_questions = build_batched_gap_questions(&local_indices);
        match subq.system_one(gap_state, gap_questions).await {
            Ok(gap_response) => {
                merge_usage_into(&mut usage_total, &gap_response);
                let gap_answers = gap_response.get("answers").cloned().unwrap_or(json!({}));
                for (local, index) in gap_indices.iter().enumerate() {
                    let projected = project_contact_answers(&gap_answers, local);
                    if let Some((_, _, Ok(judgment))) = draft.get_mut(*index)
                        && let Ok(Some(gap)) = crate::ai_subq::optional_gap_answer(&projected)
                    {
                        judgment.needs_taxonomy_gap = gap;
                    }
                }
            }
            Err(error) => {
                return (
                    draft
                        .into_iter()
                        .map(|(_, _, _)| SnapOutcome::Fatal(error.clone()))
                        .collect(),
                    usage_total,
                );
            }
        }
    }

    let mut sub_slots = Vec::new();
    for (index, (_, _, parsed)) in draft.iter().enumerate() {
        if let Ok(judgment) = parsed
            && category_needs_subcategory_followup(judgment, taxonomy, policy)
        {
            sub_slots.push((index, judgment.category.choice.clone()));
        }
    }

    if !sub_slots.is_empty() {
        let sub_cats = sub_slots
            .iter()
            .map(|(_, category)| category.clone())
            .collect::<Vec<_>>();
        let sub_items = sub_slots
            .iter()
            .map(|(index, _)| draft[*index].0.clone())
            .collect::<Vec<_>>();
        let sub_profiles = vec![FieldProfile::Full; sub_items.len()];
        let sub_state = build_batch_state(
            &sub_items,
            taxonomy,
            display_names,
            Some(&sub_cats),
            false,
            &sub_profiles,
            Some(SUBCATEGORY_RULES),
        );
        let local_slots = sub_slots
            .iter()
            .enumerate()
            .map(|(local, (_, category))| (local, category.clone()))
            .collect::<Vec<_>>();
        let sub_questions =
            build_batched_subcategory_questions(&local_slots, taxonomy, display_names);
        match subq.system_one(sub_state, sub_questions).await {
            Ok(sub_response) => {
                merge_usage_into(&mut usage_total, &sub_response);
                let sub_answers = sub_response.get("answers").cloned().unwrap_or(json!({}));
                for (local, (index, _)) in sub_slots.iter().enumerate() {
                    let projected = project_contact_answers(&sub_answers, local);
                    if let Some((_, _, Ok(judgment))) = draft.get_mut(*index)
                        && let Ok(Some(sub)) = optional_subcategory_answer(&projected)
                    {
                        judgment.subcategory = sub;
                    }
                }
            }
            Err(error) => {
                return (
                    draft
                        .into_iter()
                        .map(|(_, _, _)| SnapOutcome::Fatal(error.clone()))
                        .collect(),
                    usage_total,
                );
            }
        }
    }

    let outcomes = draft
        .into_iter()
        .enumerate()
        .map(|(index, (item, places, parsed))| match parsed {
            Ok(mut judgment) => {
                let valuable = high_value.get(index).copied().unwrap_or(false);
                synthesize_policy_answers(&mut judgment, policy);
                sanitize_subcategory_for_category(&mut judgment, taxonomy);
                let mut action = decide_cascade_action(&judgment, taxonomy, policy, valuable);
                if matches!(action, CascadeAction::Insufficient)
                    && crate::ai_subq::confirms_current_category(
                        &judgment,
                        item.current_category.as_deref(),
                        display_names,
                    )
                {
                    judgment.subcategory = crate::ai_subq::ChoiceAnswer {
                        choice: "none_fit".to_owned(),
                        confidence: 0.0,
                        probabilities: HashMap::new(),
                    };
                    action = CascadeAction::Apply;
                }
                if matches!(action, CascadeAction::Apply) {
                    clear_weak_subcategory(&mut judgment);
                }
                if matches!(action, CascadeAction::Escalate) {
                    SnapOutcome::Escalate {
                        rtt_ms: Some(rtt_ms),
                        trace: escalate_trace(
                            &item,
                            Some(rtt_ms),
                            json!({
                                "disposition": judgment.disposition.choice,
                                "disposition_confidence": judgment.disposition.confidence,
                                "category": judgment.category.choice,
                                "category_confidence": judgment.category.confidence,
                                "subcategory": judgment.subcategory.choice,
                                "subcategory_confidence": judgment.subcategory.confidence,
                                "needs_taxonomy_gap": judgment.needs_taxonomy_gap.noul,
                                "high_value": valuable,
                            }),
                        ),
                        item,
                    }
                } else {
                    SnapOutcome::Ready(Box::new(SnapPass {
                        item,
                        places,
                        judgment,
                        action,
                        rtt_ms,
                    }))
                }
            }
            Err(message) => SnapOutcome::Escalate {
                rtt_ms: Some(rtt_ms),
                trace: escalate_trace(&item, Some(rtt_ms), json!({ "error": message })),
                item,
            },
        })
        .collect();

    (outcomes, usage_total)
}

pub(crate) struct CascadeTaxonomy<'a> {
    pub(crate) taxonomy: &'a [(String, Vec<String>)],
    pub(crate) display_names: &'a HashMap<(String, Option<String>, String), String>,
    pub(crate) labels: &'a str,
}

pub(crate) async fn call_cascade_batch_unified(
    subq: &SubqClient,
    generative: &dyn InferenceProvider,
    items: &[BatchContactItem],
    it_gazetteer: &[crate::gazetteer::Place],
    ch_gazetteer: &[crate::gazetteer::Place],
    policy: SpendPolicy,
    vocabulary: CascadeTaxonomy<'_>,
) -> Result<(String, Vec<BatchItemResult<UnifiedResult>>), ProviderError> {
    let CascadeTaxonomy {
        taxonomy,
        display_names,
        labels,
    } = vocabulary;
    subq.ensure_warm().await;

    let chunk_outcomes = stream::iter(
        mixed_batch(items)
            .chunks(SNAP_CONTACT_BATCH)
            .map(|chunk| chunk.to_vec())
            .collect::<Vec<_>>(),
    )
    .map(|chunk| {
        let subq = subq.clone();
        let taxonomy = taxonomy.to_vec();
        let display_names = display_names.clone();
        async move { run_snap_contact_batch(&subq, chunk, &taxonomy, &display_names, policy).await }
    })
    .buffer_unordered(SUBQ_BATCH_CONCURRENCY)
    .collect::<Vec<_>>()
    .await;

    let mut usage_total = Map::new();
    usage_total.insert("input_tokens".to_owned(), json!(0));
    usage_total.insert("output_tokens".to_owned(), json!(0));
    usage_total.insert("calls".to_owned(), json!(0));

    let mut passes = Vec::new();
    for (outcomes, chunk_usage) in chunk_outcomes {
        let chunk_in = chunk_usage
            .get("input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let chunk_out = chunk_usage
            .get("output_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let chunk_calls = chunk_usage
            .get("calls")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let prev_in = usage_total
            .get("input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let prev_out = usage_total
            .get("output_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let prev_calls = usage_total
            .get("calls")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        usage_total.insert("input_tokens".to_owned(), json!(prev_in + chunk_in));
        usage_total.insert("output_tokens".to_owned(), json!(prev_out + chunk_out));
        usage_total.insert("calls".to_owned(), json!(prev_calls + chunk_calls));

        for outcome in outcomes {
            match outcome {
                SnapOutcome::Ready(pass) => passes.push(Ok(*pass)),
                SnapOutcome::Escalate {
                    item,
                    trace,
                    rtt_ms,
                } => passes.push(Err((item, trace, rtt_ms))),
                SnapOutcome::Fatal(error) => return Err(error),
            }
        }
    }

    let mut ready = Vec::new();
    let mut escalate_items = Vec::new();
    let mut rtts = Vec::new();
    for pass in passes {
        match pass {
            Ok(pass) => {
                rtts.push(pass.rtt_ms);
                ready.push(pass);
            }
            Err((item, _trace, rtt_ms)) => {
                if let Some(ms) = rtt_ms {
                    rtts.push(ms);
                }
                escalate_items.push(item);
            }
        }
    }

    let mut results = ready
        .into_iter()
        .map(|pass| {
            let unified = judgment_to_unified(
                &pass.judgment,
                &pass.action,
                &pass.item.source_context,
                &pass.places,
            );
            BatchItemResult {
                contact_id: pass.item.id.clone(),
                result: Ok(unified),
                raw_item_json: Some(judgment_trace(&pass.item.id, &pass).to_string()),
                source: Some("snap".to_owned()),
            }
        })
        .collect::<Vec<_>>();

    let escalated_ids = escalate_items
        .iter()
        .map(|item| item.id.clone())
        .collect::<Vec<_>>();

    for chunk in escalate_items.chunks(GENERATIVE_BATCH_SIZE) {
        let (_raw, items) = call_provider_batch_unified(
            generative,
            chunk,
            taxonomy,
            it_gazetteer,
            ch_gazetteer,
            labels,
        )
        .await?;
        results.extend(items);
    }

    let mean_rtt = if rtts.is_empty() {
        0.0
    } else {
        rtts.iter().sum::<f64>() / rtts.len() as f64
    };
    let envelope = json!({
        "cascade": {
            "snap_batch_size": SNAP_CONTACT_BATCH,
            "snap_usage": usage_total,
            "snap_rtt": { "mean_ms": mean_rtt, "samples": rtts.len() },
            "escalated": escalated_ids,
            "policy": {
                "apply_confidence": policy.apply_confidence,
                "subcategory_floor": policy.subcategory_floor,
                "cheap_skip_sub_above": policy.cheap_skip_sub_above,
                "gap_noul_threshold": policy.gap_noul_threshold,
            },
        }
    });
    Ok((envelope.to_string(), results))
}

pub(crate) async fn snap_classify(
    subq: &SubqClient,
    items: Vec<BatchContactItem>,
    taxonomy: &[(String, Vec<String>)],
    display_names: &HashMap<(String, Option<String>, String), String>,
    policy: SpendPolicy,
) -> Result<HashMap<String, (String, Option<String>)>, ProviderError> {
    subq.ensure_warm().await;
    let mut accepted = HashMap::new();
    for chunk in mixed_batch(&items).chunks(SNAP_CONTACT_BATCH) {
        let (outcomes, _) =
            run_snap_contact_batch(subq, chunk.to_vec(), taxonomy, display_names, policy).await;
        for outcome in outcomes {
            match outcome {
                SnapOutcome::Ready(pass) if pass.action == CascadeAction::Apply => {
                    let subcategory = (pass.judgment.subcategory.choice != "none_fit")
                        .then(|| pass.judgment.subcategory.choice.clone());
                    accepted.insert(
                        pass.item.id.clone(),
                        (pass.judgment.category.choice.clone(), subcategory),
                    );
                }
                SnapOutcome::Fatal(error) => return Err(error),
                _ => {}
            }
        }
    }
    Ok(accepted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str) -> BatchContactItem {
        BatchContactItem {
            id: id.to_owned(),
            country: "Italia".to_owned(),
            source_context: "[]".to_owned(),
            previous_errors: Vec::new(),
            current_category: None,
        }
    }

    #[test]
    fn mixed_batch_preserves_contacts_and_breaks_grouping() {
        let items = (0..32)
            .map(|index| item(&format!("contact-{index}")))
            .collect::<Vec<_>>();
        let mixed = mixed_batch(&items);
        let mut original_ids = items.iter().map(|item| item.id.clone()).collect::<Vec<_>>();
        let mut mixed_ids = mixed.iter().map(|item| item.id.clone()).collect::<Vec<_>>();
        original_ids.sort();
        mixed_ids.sort();
        assert_eq!(original_ids, mixed_ids);
        let ordered_ids = items
            .iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>();
        let shuffled_ids = mixed
            .iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>();
        assert_ne!(ordered_ids, shuffled_ids);
    }
}
