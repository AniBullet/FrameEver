use serde_json::Value;

pub fn is_on() -> bool {
    is_on_in(crate::automation::load_desktop_store_value().as_ref())
}

fn is_on_in(store: Option<&Value>) -> bool {
    store
        .and_then(|store| store.pointer("/general_settings/agentContentProtection"))
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn content_is_protected_unless_the_person_turned_it_off() {
        let stored =
            |value: Value| json!({ "general_settings": { "agentContentProtection": value } });
        assert!(is_on_in(None));
        assert!(is_on_in(Some(&json!({}))));
        assert!(is_on_in(Some(&stored(json!("no")))));
        assert!(is_on_in(Some(&stored(json!(true)))));
        assert!(!is_on_in(Some(&stored(json!(false)))));
    }
}
