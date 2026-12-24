// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The C code of the page for C developers is code that CI compiles and
//! runs: `examples/hangup.c`, and the clock that `tests/c/fork.c` uses.
//! `scripts/libvcon.sh test` compares what the example prints with the page.

use std::path::Path;

fn read(relative: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

#[test]
fn the_pages_c_code_is_the_code_that_ci_runs() {
    let page = read("../../website/content/docs/libvcon.md");
    let blocks: Vec<&str> = page
        .split("\n```c\n")
        .skip(1)
        .map(|rest| rest.split("```").next().unwrap_or_default())
        .collect();
    let [example, clock, _use_of_it] = blocks[..] else {
        panic!("the page has {} C blocks, not 3", blocks.len());
    };
    let program = read("examples/hangup.c");
    let program = program
        .splitn(3, '\n')
        .nth(2)
        .expect("a header of two lines");
    assert_eq!(example, program, "the first block is examples/hangup.c");
    assert!(
        clock.contains("next_tick") && read("tests/c/clock.h").contains(clock),
        "the second block is in tests/c/clock.h"
    );
}
