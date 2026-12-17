//! `Self` in a variant's fields: in its types and in its attributes.

use beals_config::{FileType, Node, ReadCx, Shape};

#[derive(Clone, Debug, PartialEq, FileType)]
#[file(tag = "kind")]
enum Step {
    One,
    Many {
        /// What follows.
        steps: Vec<Self>,
    },
    Timed {
        /// How long.
        #[file(default = Self::START, range = 0..=Self::TOP)]
        ms: u16,
    },
}

impl Step {
    const START: u16 = 5;
    const TOP: u16 = 100;
}

#[test]
fn a_variant_can_name_its_own_type() {
    let text = "kind = \"many\"\nsteps = [{ kind = \"timed\" }, { kind = \"timed\", ms = 7 }]\n";
    let node = Node::parse(text).expect("valid TOML");
    let mut cx = ReadCx::new();
    let step = Step::from_node(&node, &mut cx).expect("it reads");
    assert_eq!(cx.into_diagnostics(text), []);
    let timed = |ms| Step::Timed { ms };
    assert_eq!(
        step,
        Step::Many {
            steps: vec![timed(5), timed(7)]
        }
    );
    assert!(matches!(Step::shape(), Shape::Named("Step", _)));
    let bad = "kind = \"timed\"\nms = 101\n";
    let mut cx = ReadCx::new();
    assert_eq!(
        Step::from_node(&Node::parse(bad).expect("valid TOML"), &mut cx),
        None
    );
}

#[test]
fn a_type_defined_in_a_function_has_a_shape() {
    #[derive(Debug, PartialEq, FileType)]
    struct Local {
        /// A number.
        #[file(default = 3)]
        number: u8,
    }

    #[derive(Debug, PartialEq, FileType)]
    enum Mode {
        A,
        B,
    }

    assert!(matches!(Local::shape(), Shape::Named("Local", _)));
    assert!(matches!(Mode::shape(), Shape::Named("Mode", _)));
}
