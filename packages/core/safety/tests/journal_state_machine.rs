use std::fs;
use std::path::PathBuf;

use paredit_core_cli::shared::apply_byte_span_edits;
use paredit_core_safety::journal::UndoJournalFile;
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::{ByteOffset, ByteSpan};
use paredit_dev_test_support::proptest_state_machine::{
    ReferenceStateMachine, StateMachineTest, prop_state_machine,
};
use proptest::prelude::*;
use tempfile::TempDir;

const SEEDS: [&str; 3] = ["", "(a)\n", "(a 。)"];
const ACTIONS: [Action; 5] = [
    Action::Append,
    Action::Replace,
    Action::MultiReplace,
    Action::Undo,
    Action::External,
];

#[derive(Clone, Copy, Debug)]
enum Action {
    Append,
    Replace,
    MultiReplace,
    Undo,
    External,
}

#[derive(Clone, Debug)]
struct Model {
    text: String,
    journal: Option<(String, String)>,
}

impl Model {
    fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            journal: None,
        }
    }

    fn written(&self, action: Action) -> String {
        match action {
            Action::Append => format!("{}λ", self.text),
            Action::MultiReplace => format!("X{}λ", self.text),
            Action::Replace if self.text == "(b)\n" => "(a)\n".to_owned(),
            Action::Replace => "(b)\n".to_owned(),
            _ => unreachable!(),
        }
    }

    fn step(&mut self, action: Action) {
        match action {
            Action::Append | Action::Replace | Action::MultiReplace => {
                let after = self.written(action);
                self.journal = Some((self.text.clone(), after.clone()));
                self.text = after;
            }
            Action::Undo => {
                if let Some((before, after)) = &self.journal {
                    if self.text == *after {
                        self.text = before.clone();
                    }
                }
            }
            Action::External => self.text.push('!'),
        }
    }
}

struct Reference;
impl ReferenceStateMachine for Reference {
    type State = Model;
    type Transition = Action;

    fn init_state() -> BoxedStrategy<Model> {
        proptest::sample::select(SEEDS.to_vec())
            .prop_map(Model::new)
            .boxed()
    }

    fn transitions(_: &Model) -> BoxedStrategy<Action> {
        proptest::sample::select(ACTIONS.to_vec()).boxed()
    }

    fn apply(mut state: Model, action: &Action) -> Model {
        state.step(*action);
        state
    }
}

struct Subject {
    _dir: TempDir,
    path: PathBuf,
    journal: Option<UndoJournalFile>,
}

struct JournalMachine;
impl StateMachineTest for JournalMachine {
    type SystemUnderTest = Subject;
    type Reference = Reference;

    fn init_test(model: &Model) -> Subject {
        let dir = tempfile::tempdir().expect("temporary directory");
        let path = dir.path().join("document.lisp");
        fs::write(&path, &model.text).expect("initial file");
        Subject {
            _dir: dir,
            path,
            journal: None,
        }
    }

    fn apply(mut subject: Subject, model: &Model, action: Action) -> Subject {
        let before = fs::read_to_string(&subject.path).expect("read file");
        match action {
            Action::Append | Action::Replace | Action::MultiReplace => {
                let (start, replacement) = match action {
                    Action::Append | Action::MultiReplace => (before.len(), "λ".to_owned()),
                    Action::Replace if before == "(b)\n" => (0, "(a)\n".to_owned()),
                    Action::Replace => (0, "(b)\n".to_owned()),
                    _ => unreachable!(),
                };
                let span = ByteSpan::new(ByteOffset::new(start), ByteOffset::new(before.len()));
                let edits = if matches!(action, Action::MultiReplace) {
                    vec![
                        (
                            ByteSpan::new(ByteOffset::new(0), ByteOffset::new(0)),
                            "X".to_owned(),
                        ),
                        (span, replacement),
                    ]
                } else {
                    vec![(span, replacement)]
                };
                subject.journal = Some(
                    UndoJournalFile::record(
                        subject.path.clone(),
                        &before,
                        &edits,
                        Dialect::CommonLisp,
                    )
                    .expect("record valid edit"),
                );
                let after = apply_byte_span_edits(&before, edits).expect("apply valid edits");
                assert_eq!(after, model.text, "forward edit");
                fs::write(&subject.path, after).expect("write edit");
            }
            Action::Undo => {
                if let Some(journal) = &subject.journal {
                    let result = journal.restore(&before);
                    let expected_success = model
                        .journal
                        .as_ref()
                        .is_some_and(|(_, after)| before == *after);
                    assert_eq!(result.is_ok(), expected_success, "undo acceptance");
                    match result {
                        Ok(restored) => fs::write(&subject.path, restored).expect("write undo"),
                        Err(_) => assert_eq!(
                            fs::read(&subject.path).expect("read after refusal"),
                            before.as_bytes(),
                            "refused undo must not change file"
                        ),
                    }
                }
            }
            Action::External => {
                fs::write(&subject.path, format!("{before}!")).expect("external edit");
            }
        }
        Self::check_invariants(&subject, model);
        subject
    }

    fn check_invariants(subject: &Subject, model: &Model) {
        assert_eq!(
            fs::read(&subject.path).expect("read file"),
            model.text.as_bytes()
        );
    }
}

prop_state_machine! {
    #![proptest_config(proptest::test_runner::Config {
        failure_persistence: Some(Box::new(proptest::test_runner::FileFailurePersistence::Direct(concat!(
            env!("CARGO_MANIFEST_DIR"), "/proptest-regressions/journal_state_machine.txt"
        )))),
        ..proptest::test_runner::Config::default()
    })]
    #[test]
    fn random_journal_sequences(sequential 1..80 => JournalMachine);
}

#[test]
fn exhaustive_journal_sequences() {
    const DEPTH: usize = 4;
    #[derive(Default)]
    struct Counts {
        sequences: usize,
        success: usize,
        double: usize,
        external: usize,
    }

    fn run(seed: &str, trace: &[Action], counts: &mut Counts) {
        let mut model = Model::new(seed);
        let mut subject = JournalMachine::init_test(&model);
        let mut previous_undo_succeeded = false;
        let mut external_since_write = false;
        JournalMachine::check_invariants(&subject, &model);
        for action in trace {
            if matches!(action, Action::Undo) {
                if let Some((_, after)) = &model.journal {
                    if model.text == *after {
                        counts.success += 1;
                        previous_undo_succeeded = true;
                    } else {
                        if previous_undo_succeeded {
                            counts.double += 1;
                        }
                        if external_since_write {
                            counts.external += 1;
                        }
                        previous_undo_succeeded = false;
                    }
                }
            } else if matches!(action, Action::External) {
                external_since_write |= model
                    .journal
                    .as_ref()
                    .is_some_and(|(_, after)| model.text == *after);
                previous_undo_succeeded = false;
            } else {
                external_since_write = false;
                previous_undo_succeeded = false;
            }
            model.step(*action);
            subject = JournalMachine::apply(subject, &model, *action);
        }
    }

    fn enumerate(seed: &str, trace: &mut Vec<Action>, counts: &mut Counts) {
        run(seed, trace, counts);
        counts.sequences += 1;
        if trace.len() == DEPTH {
            return;
        }
        for action in ACTIONS {
            trace.push(action);
            enumerate(seed, trace, counts);
            trace.pop();
        }
    }

    let mut counts = Counts::default();
    for seed in SEEDS {
        enumerate(seed, &mut Vec::new(), &mut counts);
    }
    assert_eq!(counts.sequences, SEEDS.len() * (1 + 5 + 25 + 125 + 625));
    assert!(counts.success > 0 && counts.double > 0 && counts.external > 0);
    eprintln!(
        "depth {DEPTH}: {} sequences, {} successful undo, {} double undo refusals, {} external edit refusals",
        counts.sequences, counts.success, counts.double, counts.external
    );
}

#[test]
fn counted_random_journal_sequences() {
    use proptest::test_runner::{Config, RngAlgorithm, RngSeed, TestRunner};
    use std::cell::RefCell;

    const CASES: u32 = 256;
    const SEED: u64 = 12345;
    #[derive(Default)]
    struct Counts {
        sequences: usize,
        success: usize,
        double: usize,
        external: usize,
        refusals: usize,
    }

    let cases = RefCell::new(Vec::new());
    let config = Config {
        cases: CASES,
        rng_seed: RngSeed::Fixed(SEED),
        rng_algorithm: RngAlgorithm::ChaCha,
        failure_persistence: Some(Box::new(
            proptest::test_runner::FileFailurePersistence::Direct(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/proptest-regressions/journal_counted_state_machine.txt"
            )),
        )),
        ..Config::default()
    };
    let mut runner = TestRunner::new(config.clone());
    runner
        .run(
            &Reference::sequential_strategy(1..80),
            |(initial, transitions, seen)| {
                let mut model = initial.clone();
                let mut successful_undo = false;
                let mut external_since_write = false;
                let mut case = Counts::default();
                for action in &transitions {
                    match action {
                        Action::Undo => {
                            if let Some((_, after)) = &model.journal {
                                if model.text == *after {
                                    case.success += 1;
                                    successful_undo = true;
                                } else {
                                    case.refusals += 1;
                                    if successful_undo {
                                        case.double += 1;
                                    }
                                    if external_since_write {
                                        case.external += 1;
                                    }
                                    successful_undo = false;
                                }
                            }
                        }
                        Action::External => {
                            external_since_write |= model
                                .journal
                                .as_ref()
                                .is_some_and(|(_, after)| model.text == *after);
                            successful_undo = false;
                        }
                        _ => {
                            external_since_write = false;
                            successful_undo = false;
                        }
                    }
                    model.step(*action);
                }
                JournalMachine::test_sequential(config.clone(), initial, transitions, seen);
                cases.borrow_mut().push(case);
                Ok(())
            },
        )
        .expect("generated journal sequences");
    // Proptest replays persisted failures before generating the configured cases.
    let cases = cases.into_inner();
    let replayed = cases
        .len()
        .checked_sub(CASES as usize)
        .expect("generated cases");
    let mut counts = Counts::default();
    for case in &cases[replayed..] {
        counts.sequences += 1;
        counts.success += case.success;
        counts.double += case.double;
        counts.external += case.external;
        counts.refusals += case.refusals;
    }
    assert!(counts.success > 0 && counts.double > 0 && counts.external > 0 && counts.refusals > 0);
    eprintln!(
        "ChaCha seed {SEED}, {} generated sequences, {replayed} replayed: {} successful undo, {} double undo refusals, {} external edit refusals, {} total refusals",
        counts.sequences, counts.success, counts.double, counts.external, counts.refusals
    );
}
