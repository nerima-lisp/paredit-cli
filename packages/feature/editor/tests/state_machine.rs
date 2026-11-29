use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};

use paredit_dev_test_support::proptest_state_machine::{
    prop_state_machine, ReferenceStateMachine, StateMachineTest,
};
use paredit_feature_editor::{DocumentStore, EditorAction, EditorSession};
use proptest::prelude::*;

const ACTIONS: [EditorAction; 14] = [
    EditorAction::Insert('a'),
    EditorAction::Insert('λ'),
    EditorAction::Newline,
    EditorAction::Backspace,
    EditorAction::Delete,
    EditorAction::Left,
    EditorAction::Right,
    EditorAction::Up,
    EditorAction::Down,
    EditorAction::Home,
    EditorAction::End,
    EditorAction::Save,
    EditorAction::Undo,
    EditorAction::Redo,
];
const SEEDS: [&str; 4] = ["", "(a)", "a", "λx\n"];

#[derive(Clone, Debug)]
struct Snapshot {
    text: Vec<char>,
    position: usize,
}

#[derive(Clone, Debug)]
struct Model {
    current: Snapshot,
    saved: String,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
}

impl Model {
    fn new(text: &str) -> Self {
        Self {
            current: Snapshot {
                text: text.chars().collect(),
                position: 0,
            },
            saved: text.to_owned(),
            undo: vec![],
            redo: vec![],
        }
    }

    fn text(&self) -> String {
        self.current.text.iter().collect()
    }

    fn line_start(&self) -> usize {
        self.current.text[..self.current.position]
            .iter()
            .rposition(|c| *c == '\n')
            .map_or(0, |i| i + 1)
    }

    fn line_end(&self) -> usize {
        self.current.text[self.current.position..]
            .iter()
            .position(|c| *c == '\n')
            .map_or(self.current.text.len(), |i| self.current.position + i)
    }

    fn step(&mut self, action: EditorAction) {
        let pos = self.current.position;
        let before = self.current.clone();
        let mut edited = false;
        match action {
            EditorAction::Insert(c) => {
                self.current.text.insert(pos, c);
                self.current.position += 1;
                edited = true;
            }
            EditorAction::Newline => {
                self.current.text.insert(pos, '\n');
                self.current.position += 1;
                edited = true;
            }
            EditorAction::Backspace if pos > 0 => {
                self.current.text.remove(pos - 1);
                self.current.position -= 1;
                edited = true;
            }
            EditorAction::Delete if pos < self.current.text.len() => {
                self.current.text.remove(pos);
                edited = true;
            }
            EditorAction::Left => self.current.position = pos.saturating_sub(1),
            EditorAction::Right => self.current.position = (pos + 1).min(self.current.text.len()),
            EditorAction::Home => self.current.position = self.line_start(),
            EditorAction::End => self.current.position = self.line_end(),
            EditorAction::Up => {
                let start = self.line_start();
                if start > 0 {
                    let previous_end = start - 1;
                    let previous_start = self.current.text[..previous_end]
                        .iter()
                        .rposition(|c| *c == '\n')
                        .map_or(0, |i| i + 1);
                    self.current.position =
                        previous_start + (pos - start).min(previous_end - previous_start);
                }
            }
            EditorAction::Down => {
                let start = self.line_start();
                let end = self.line_end();
                if end < self.current.text.len() {
                    let next_start = end + 1;
                    let next_end = self.current.text[next_start..]
                        .iter()
                        .position(|c| *c == '\n')
                        .map_or(self.current.text.len(), |i| next_start + i);
                    self.current.position = next_start + (pos - start).min(next_end - next_start);
                }
            }
            EditorAction::Save => self.saved = self.text(),
            EditorAction::Undo => {
                if let Some(previous) = self.undo.pop() {
                    self.redo.push(before.clone());
                    self.current = previous;
                }
            }
            EditorAction::Redo => {
                if let Some(next) = self.redo.pop() {
                    self.undo.push(before.clone());
                    self.current = next;
                }
            }
            _ => {}
        }
        if edited {
            self.undo.push(before);
            self.redo.clear();
        }
    }
}

struct Reference;
impl ReferenceStateMachine for Reference {
    type State = Model;
    type Transition = EditorAction;
    fn init_state() -> BoxedStrategy<Model> {
        proptest::sample::select(SEEDS.to_vec())
            .prop_map(Model::new)
            .boxed()
    }
    fn transitions(_: &Model) -> BoxedStrategy<EditorAction> {
        proptest::sample::select(ACTIONS.to_vec()).boxed()
    }
    fn apply(mut state: Model, action: &EditorAction) -> Model {
        state.step(*action);
        state
    }
}

#[derive(Default)]
struct MemoryStore(RefCell<String>);
impl DocumentStore for MemoryStore {
    fn load(&self, _: &Path) -> io::Result<String> {
        Ok(self.0.borrow().clone())
    }
    fn save(&self, _: &Path, text: &str) -> io::Result<()> {
        *self.0.borrow_mut() = text.to_owned();
        Ok(())
    }
}

struct Subject {
    session: EditorSession,
    store: MemoryStore,
    initial: String,
    trace: Vec<EditorAction>,
}
struct EditorMachine;
impl StateMachineTest for EditorMachine {
    type SystemUnderTest = Subject;
    type Reference = Reference;
    fn init_test(model: &Model) -> Subject {
        Subject {
            session: EditorSession::new(PathBuf::from("fixture.lisp"), model.text()),
            store: MemoryStore(RefCell::new(model.saved.clone())),
            initial: model.text(),
            trace: Vec::new(),
        }
    }
    fn apply(mut subject: Subject, model: &Model, action: EditorAction) -> Subject {
        let before = subject.session.buffer().to_text();
        let result = subject
            .session
            .apply(action, &subject.store)
            .expect("in-memory operation");
        if result.changed
            && matches!(
                action,
                EditorAction::Insert(_)
                    | EditorAction::Newline
                    | EditorAction::Backspace
                    | EditorAction::Delete
            )
        {
            let after = subject.session.buffer().to_text();
            let mut probe_model = Model::new(&subject.initial);
            let mut probe = Self::init_test(&probe_model);
            for prior in subject.trace.iter().copied().chain(std::iter::once(action)) {
                probe
                    .session
                    .apply(prior, &probe.store)
                    .expect("in-memory operation");
                probe_model.step(prior);
                Self::check_invariants(&probe, &probe_model);
            }
            let redo = probe
                .session
                .apply(EditorAction::Redo, &probe.store)
                .unwrap();
            probe_model.step(EditorAction::Redo);
            Self::check_invariants(&probe, &probe_model);
            assert!(!redo.changed, "new edit must clear redo");
            assert_eq!(probe.session.buffer().to_text(), after);
            let undo = probe
                .session
                .apply(EditorAction::Undo, &probe.store)
                .unwrap();
            probe_model.step(EditorAction::Undo);
            Self::check_invariants(&probe, &probe_model);
            assert!(undo.changed);
            assert_eq!(
                probe.session.buffer().to_text(),
                before,
                "undo must restore text before edit"
            );
            let redo = probe
                .session
                .apply(EditorAction::Redo, &probe.store)
                .unwrap();
            probe_model.step(EditorAction::Redo);
            Self::check_invariants(&probe, &probe_model);
            assert!(redo.changed);
            assert_eq!(probe.session.buffer().to_text(), after);
        }
        subject.trace.push(action);
        Self::check_invariants(&subject, model);
        subject
    }
    fn check_invariants(subject: &Subject, model: &Model) {
        let buffer = subject.session.buffer();
        let cursor = subject.session.cursor();
        assert!(cursor.line() < buffer.line_count());
        assert!(cursor.column() <= buffer.line(cursor.line()).unwrap().chars().count());
        let text = buffer.to_text();
        assert_eq!(text, model.text());
        let prefix = &model.current.text[..model.current.position];
        let line = prefix.iter().filter(|c| **c == '\n').count();
        let column = prefix.iter().rev().take_while(|c| **c != '\n').count();
        assert_eq!((cursor.line(), cursor.column()), (line, column));
        assert_eq!(subject.session.is_dirty(), text != model.saved);
        assert_eq!(*subject.store.0.borrow(), model.saved);
    }
}

prop_state_machine! {
    #![proptest_config(proptest::test_runner::Config {
        failure_persistence: Some(Box::new(proptest::test_runner::FileFailurePersistence::Direct(concat!(
            env!("CARGO_MANIFEST_DIR"), "/proptest-regressions/state_machine.txt"
        )))),
        ..proptest::test_runner::Config::default()
    })]
    #[test]
    fn random_editor_sequences(sequential 1..80 => EditorMachine);
}

#[test]
fn exhaustive_editor_sequences() {
    const DEPTH: usize = 4;
    fn run(seed: &str, trace: &[EditorAction]) {
        let mut model = Model::new(seed);
        let mut subject = EditorMachine::init_test(&model);
        EditorMachine::check_invariants(&subject, &model);
        for action in trace {
            model.step(*action);
            subject = EditorMachine::apply(subject, &model, *action);
        }
    }
    fn enumerate(seed: &str, trace: &mut Vec<EditorAction>, count: &mut usize) {
        run(seed, trace);
        *count += 1;
        if trace.len() == DEPTH {
            return;
        }
        for action in ACTIONS {
            trace.push(action);
            enumerate(seed, trace, count);
            trace.pop();
        }
    }
    let mut count = 0;
    for seed in SEEDS {
        enumerate(seed, &mut Vec::new(), &mut count);
    }
    assert_eq!(
        count,
        SEEDS.len() * (1 + 14 + 14 * 14 + 14 * 14 * 14 + 14 * 14 * 14 * 14)
    );
    eprintln!("depth {DEPTH}: {count} sequences");
}
