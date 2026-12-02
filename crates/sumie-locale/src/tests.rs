use std::collections::{BTreeMap, BTreeSet};

use super::{EN, Language, Locale, ZH_TW, choice_key, help_key, label_key};
use sumie_config::{Kind, settings};

#[test]
fn translations_match_source_keys_and_placeholders() {
    let mut english: BTreeMap<String, String> = EN.clone();
    for info in settings() {
        english.insert(label_key(&info), info.label.clone());
        english.insert(help_key(&info), info.description.clone());
        if let Kind::Choice(choices) = &info.kind {
            for choice in choices {
                if info.path == "language" && choice.value != "auto" {
                    continue;
                }
                english.insert(choice_key(&info, choice), choice.label.clone());
            }
        }
    }
    // Each catalog records the English revision its translator reviewed, including schema text.
    let bytes = english
        .iter()
        .flat_map(|(key, text)| [key, text])
        .flat_map(|s| s.bytes().chain([0]));
    let hash = bytes.fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    for file in [
        include_str!("../locales/zh-TW.toml"),
        include_str!("../locales/zh-CN.toml"),
        include_str!("../locales/ja.toml"),
    ] {
        assert_eq!(
            file.lines().next().unwrap(),
            format!("# English source: {hash:016x}"),
            "review changed English text before updating the catalog revision"
        );
    }
    let expected: BTreeSet<_> = ZH_TW.keys().collect();
    assert_eq!(english.keys().collect::<BTreeSet<_>>(), expected);
    for locale in [Locale::ZhTw, Locale::ZhCn, Locale::Ja] {
        let catalog = locale.catalog();
        assert_eq!(
            catalog.keys().collect::<BTreeSet<_>>(),
            expected,
            "{locale:?}"
        );
        for (key, source) in &english {
            let text = &catalog[key];
            assert!(!text.is_empty(), "{locale:?}: {key} is empty");
            assert_matching_placeholders(locale, key, source, text);
        }
    }
}

fn assert_matching_placeholders(locale: Locale, key: &str, source: &str, text: &str) {
    let [source, translation] = [source, text].map(|text| {
        text.split('{')
            .skip(1)
            .filter_map(|part| part.split_once('}').map(|(name, _)| name))
            .collect::<BTreeSet<_>>()
    });
    assert_eq!(
        source, translation,
        "{locale:?}: {key} placeholder names differ"
    );
}

#[test]
#[should_panic(expected = "Ja: ui.binding-conflict placeholder names differ")]
fn translation_with_extra_placeholder_fails() {
    assert_matching_placeholders(
        Locale::Ja,
        "ui.binding-conflict",
        "{action} already uses {chord}.",
        "{chord} {action} {key}",
    );
}

#[test]
fn localized_messages_are_selected() {
    assert_eq!(Locale::ZhCn.get("ui.default"), Some("默认值：{value}"));
    assert_eq!(Locale::Ja.get("ui.default"), Some("デフォルト：{value}"));
    assert_eq!(Locale::ZhTw.get("ui.default"), Some("預設值：{value}"));
    assert_eq!(Locale::ZhTw.get("undefined"), None);
}

#[test]
fn language_overrides_environment_and_auto_uses_locale_precedence() {
    let environment = |name: &str| match name {
        "LC_ALL" => Some(String::new()),
        "LC_MESSAGES" => Some("zh_HK.UTF-8".to_owned()),
        "LANG" => Some("ja_JP.UTF-8".to_owned()),
        _ => None,
    };
    assert_eq!(
        Locale::resolve(Language::En, |_| panic!(
            "explicit language read environment"
        )),
        Locale::En
    );
    assert_eq!(Locale::resolve(Language::Auto, environment), Locale::ZhTw);
    assert_eq!(
        Locale::resolve(Language::Auto, |name| (name == "LANG")
            .then(|| "ja_JP.UTF-8".into())),
        Locale::Ja
    );
    assert_eq!(
        Locale::resolve(Language::Auto, |name| match name {
            "LC_ALL" => Some("C.UTF-8".into()),
            "LC_MESSAGES" => Some("zh_TW".into()),
            _ => None,
        }),
        Locale::En
    );
    assert_eq!(Locale::from_tag("zh-Hant"), Locale::ZhTw);
    assert_eq!(Locale::from_tag("zh_CN.GB18030"), Locale::ZhCn);
}

#[test]
fn chinese_script_takes_precedence_over_region() {
    assert_eq!(Locale::from_tag("zh-Hans-TW"), Locale::ZhCn);
    assert_eq!(Locale::from_tag("ZH_hAnS_HK.UTF-8"), Locale::ZhCn);
    assert_eq!(Locale::from_tag("zh-Hant-CN"), Locale::ZhTw);
    assert_eq!(Locale::from_tag("zh-Latn-TW"), Locale::ZhTw);
}
