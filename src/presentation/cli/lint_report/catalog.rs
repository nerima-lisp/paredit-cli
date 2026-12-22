use super::*;

/// The `--deny`/`--warn` promotions and demotions this run asked for.
///
/// Resolved after the run's custom rules have loaded (FR-E16), so a
/// `lint.deny`/`lint.warn` (or `--deny`/`--warn`) naming one of them resolves
/// against the loaded ruleset rather than only the shipped catalogue. A typo'd
/// rule or category name — one that matches neither — still fails the run
/// rather than quietly changing nothing: the whole point of the flag is to
/// change what fails CI.
///
/// Every custom rule's own declared severity is seeded first, before any
/// selector is applied. Without it, a custom finding's severity for the CI
/// gate would fall through `SeverityOverrides::severity_of` to the shipped
/// catalogue's "unknown name" default of `Error` — silently gating an
/// `--fail-on error` run on a custom rule the project itself shipped at
/// `warning`. An explicit `--deny`/`--warn` naming that rule is applied
/// afterward and still wins, since [`SeverityOverrides::apply`] always
/// inserts over whatever [`SeverityOverrides::seed`] left behind.
pub(super) fn resolve_severity_overrides(
    args: &LintReportArgs,
    custom: &CustomRules,
) -> CliResult<SeverityOverrides> {
    let mut overrides = SeverityOverrides::new();
    for (name, _category, _description, severity, _fixable) in custom.catalog() {
        overrides.seed(name, severity);
    }
    let custom_rules: Vec<&'static str> = custom.names().collect();
    for selector in &args.warn {
        apply_severity_override(&mut overrides, selector, Severity::Warning, &custom_rules)?;
    }
    // `--deny` is applied second so it wins a same-selector tie, matching the
    // reading that the stricter flag is the deliberate one.
    for selector in &args.deny {
        apply_severity_override(&mut overrides, selector, Severity::Error, &custom_rules)?;
    }
    Ok(overrides)
}

/// Parses every `--rule-arg <rule>.<key>=<value>` against the rules' declared
/// knobs.
///
/// Each part is checked: the rule must exist, it must declare that key, and the
/// value must be an integer. A silently ignored override would leave a CI gate
/// running with a threshold nobody set.
pub(super) fn resolve_rule_settings(args: &LintReportArgs) -> CliResult<RuleSettings> {
    let mut settings = RuleSettings::new();
    for argument in &args.rule_args {
        let (target, value) = argument.split_once('=').ok_or_else(|| {
            paredit_core_cli::error::FeatureRefusal::message(
                paredit_core_cli::diagnosis::ErrorCode::ArgumentFlagCombination,
                format!("malformed --rule-arg {argument:?}; expected <rule>.<key>=<value>"),
            )
        })?;
        let (rule, key) = target.rsplit_once('.').ok_or_else(|| {
            paredit_core_cli::error::FeatureRefusal::message(
                paredit_core_cli::diagnosis::ErrorCode::ArgumentFlagCombination,
                format!("malformed --rule-arg {argument:?}; expected <rule>.<key>=<value>"),
            )
        })?;
        if !RULES.contains(&rule) {
            let suggestion =
                paredit_core_lint_engine::error::did_you_mean(RULES.iter().copied(), rule);
            return Err(paredit_core_cli::error::FeatureRefusal::message(
                paredit_core_cli::diagnosis::ErrorCode::ArgumentFlagCombination,
                format!("unknown lint rule {rule:?} in --rule-arg {argument:?}{suggestion}"),
            )
            .into());
        }
        let Some(declared) = rule_setting(rule, key) else {
            let valid: Vec<&str> = crate::lint::report::rule_settings(rule)
                .iter()
                .map(|setting| setting.key())
                .collect();
            let suggestion =
                paredit_core_lint_engine::error::did_you_mean(valid.iter().copied(), key);
            return Err(paredit_core_cli::error::FeatureRefusal::message(
                paredit_core_cli::diagnosis::ErrorCode::ArgumentFlagCombination,
                format!(
                    "lint rule {rule:?} has no setting {key:?}; valid settings: {}{suggestion}",
                    if valid.is_empty() {
                        "(none)".to_owned()
                    } else {
                        valid.join(", ")
                    }
                ),
            )
            .into());
        };
        let parsed: i64 =
            value
                .parse()
                .map_err(|_| paredit_core_cli::ArgumentError::FlagCombination {
                    message: format!(
                        "--rule-arg {argument:?} needs an integer value (the default is {})",
                        declared.default()
                    ),
                })?;
        settings.set(rule, key, parsed);
    }
    Ok(settings)
}
