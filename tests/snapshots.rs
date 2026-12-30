// SPDX-FileCopyrightText: Copyright 2026 Puneet Matharu
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::collections::HashMap;
use std::path::PathBuf;

use cmakefmt::spec::registry::CommandRegistry;
use cmakefmt::{
    format_source, format_source_with_registry, CaseStyle, Config, ContinuationAlign, DangleAlign,
    PerCommandConfig, WrapAfterFirstArgAlign,
};
use cmakefmt::{formatter, parser};

// --- Parser edge-case / coverage tests ---

#[test]
fn barrier_text_inside_literals_is_not_a_directive() {
    let source = "message([=[\n# fmt: off\n]=])\n";
    insta::assert_snapshot!(format_source(source, &Config::default()).unwrap(), @r#"
    message(
      [=[
    # fmt: off
    ]=])
    "#);
    for marker in [
        "# fmt: off",
        "# fmt: on",
        "# cmakefmt: off",
        "# cmakefmt: on",
        "# cmake-format: off",
        "# cmake-format: on",
        "# ~~~",
    ] {
        for source in [
            format!("message([==[\n{marker}\n]==])\n"),
            format!("message(\"a\n{marker}\nb\")\n"),
            format!("#[==[\n{marker}\n]==]\nset( A x )\n"),
            format!("message(\"escaped\\\"quote\n{marker}\nb\")\n"),
        ] {
            for ranges in [vec![], vec![std::ops::RangeInclusive::new(1, 5)]] {
                let config = Config::default();
                let output = cmakefmt::format_source_ranges_with_registry(
                    &source,
                    &config,
                    CommandRegistry::builtins(),
                    &ranges,
                )
                .unwrap();
                assert!(cmakefmt::semantic::semantic_equivalent(&source, &output));
                assert_eq!(
                    cmakefmt::format_source_ranges_with_registry(
                        &output,
                        &config,
                        CommandRegistry::builtins(),
                        &ranges
                    )
                    .unwrap(),
                    output
                );
            }
        }
    }
    let source = "message(foo([=[))\n# fmt: off\n\"unterminated\n# fmt: on\nset( A x )\n";
    assert_eq!(
        format_source(source, &Config::default()).unwrap(),
        "message(foo([=[))\n# fmt: off\n\"unterminated\n# fmt: on\nset(A x)\n"
    );
    // Syntax inside a real disabled region is deliberately not scanned.
    let source = "# fmt: off\n\"unterminated [=[\n# fmt: on\nset( A x )\n";
    assert_eq!(
        format_source(source, &Config::default()).unwrap(),
        "# fmt: off\n\"unterminated [=[\n# fmt: on\nset(A x)\n"
    );
}

#[test]
fn hanging_layout_budgets_the_closing_parenthesis() {
    let source = "foo(aaaaaaaa bbbbbbbb)\n";
    let config = Config {
        line_width: 12,
        require_valid_layout: true,
        ..Config::default()
    };
    let output = format_source(source, &config).unwrap();
    insta::assert_snapshot!(output, @r#"
    foo(
      aaaaaaaa
      bbbbbbbb)
    "#);
    for width in [12, 13, 14] {
        for dangle_parens in [false, true] {
            let config = Config {
                line_width: width,
                dangle_parens,
                ..config.clone()
            };
            for ranges in [vec![], vec![std::ops::RangeInclusive::new(1, 1)]] {
                let output = cmakefmt::format_source_ranges_with_registry(
                    source,
                    &config,
                    CommandRegistry::builtins(),
                    &ranges,
                )
                .unwrap();
                assert!(output.lines().all(|line| line.chars().count() <= width));
                assert!(cmakefmt::semantic::semantic_equivalent(source, &output));
                assert_eq!(
                    cmakefmt::format_source_ranges_with_registry(
                        &output,
                        &config,
                        CommandRegistry::builtins(),
                        &ranges
                    )
                    .unwrap(),
                    output
                );
            }
        }
    }
}

#[test]
fn wrap_after_first_arg_budgets_the_closing_parenthesis_issue_259() {
    let source = "cmd(FATAL_ERROR name \"aaaaaaaaaaaaaaaaa\")\n";
    let config = Config {
        line_width: 40,
        wrap_after_first_arg: true,
        ..Config::default()
    };
    let output = format_source(source, &config).unwrap();
    insta::assert_snapshot!(output, @r#"
    cmd(FATAL_ERROR
        name "aaaaaaaaaaaaaaaaa")
    "#);

    for width in [39, 40, 41] {
        for alignment in [
            WrapAfterFirstArgAlign::UnderFirstArg,
            WrapAfterFirstArgAlign::DefaultIndent,
        ] {
            let variant = Config {
                line_width: width,
                wrap_after_first_arg_align: alignment,
                ..config.clone()
            };
            for source in [source.to_owned(), format!("if(ON)\n{source}endif()\n")] {
                let output = format_source(&source, &variant).unwrap();
                assert!(!output.lines().any(|line| line.trim() == ")"));
                assert!(output.lines().all(|line| line.chars().count() <= width));
                assert!(cmakefmt::semantic::semantic_equivalent(&source, &output));
                assert_eq!(format_source(&output, &variant).unwrap(), output);
            }
        }
    }

    // Explicitly requested dangling parens still keep the arguments inline.
    let dangling = Config {
        dangle_parens: true,
        ..config
    };
    insta::assert_snapshot!(format_source(source, &dangling).unwrap(), @r#"
    cmd(FATAL_ERROR name "aaaaaaaaaaaaaaaaa"
    )
    "#);

    // A following keyword section puts the closer elsewhere, so the first
    // line can still use the full width for positional arguments.
    let source = "set(VAR VALUE1 CACHE STRING DOC)\n";
    let config = Config {
        line_width: 14,
        max_lines_hwrap: 0,
        wrap_after_first_arg: true,
        ..Config::default()
    };
    let output = format_source(source, &config).unwrap();
    assert!(output.starts_with("set(VAR VALUE1\n"), "{output}");
    assert!(cmakefmt::semantic::semantic_equivalent(source, &output));
    assert_eq!(format_source(&output, &config).unwrap(), output);
}

#[test]
fn compact_layouts_use_effective_command_width() {
    let source = "foo(aaaa bbbb cccc dddd)\n";
    let config = Config::from_yaml_str(
        "format:\n  line_width: 80\nper_command_overrides:\n  foo:\n    line_width: 15\n",
    )
    .unwrap();
    let output = format_source(source, &config).unwrap();
    insta::assert_snapshot!(output, @r#"
    foo(aaaa bbbb
        cccc dddd)
    "#);
    for (global, local) in [(80, 15), (15, 80)] {
        let config = Config::from_yaml_str(&format!("format:\n  line_width: {global}\nper_command_overrides:\n  foo:\n    line_width: {local}\n")).unwrap();
        let control = Config {
            line_width: local,
            ..Config::default()
        };
        for source in [source, "foo(aaaa bbbb cccc dddd eeee ffff)\n"] {
            for ranges in [vec![], vec![std::ops::RangeInclusive::new(1, 1)]] {
                let output = cmakefmt::format_source_ranges_with_registry(
                    source,
                    &config,
                    CommandRegistry::builtins(),
                    &ranges,
                )
                .unwrap();
                assert_eq!(output, format_source(source, &control).unwrap());
                assert!(output.lines().all(|line| line.chars().count() <= local));
                assert!(cmakefmt::semantic::semantic_equivalent(source, &output));
                assert_eq!(
                    cmakefmt::format_source_ranges_with_registry(
                        &output,
                        &config,
                        CommandRegistry::builtins(),
                        &ranges
                    )
                    .unwrap(),
                    output
                );
            }
        }
    }
}

#[test]
fn bracket_comment_continuations_preserve_raw_whitespace() {
    let source = "set(A x) #[=[tail\ntext]=]\n";
    insta::assert_snapshot!(format_source(source, &Config::default()).unwrap(), @r#"
    set(A x) #[=[tail
    text]=]
    "#);
    for source in [
        source,
        "set(A #[=[hello\n  text]=]\n x)\n",
        "if(ON)\n#[=[hello\n  text]=]\nendif()\n",
    ] {
        for use_tabchars in [false, true] {
            for max_pargs_hwrap in [0, 20] {
                let config = Config {
                    use_tabchars,
                    max_pargs_hwrap,
                    ..Config::default()
                };
                for ranges in [vec![], vec![std::ops::RangeInclusive::new(1, 3)]] {
                    let output = cmakefmt::format_source_ranges_with_registry(
                        source,
                        &config,
                        CommandRegistry::builtins(),
                        &ranges,
                    )
                    .unwrap();
                    assert!(cmakefmt::semantic::semantic_equivalent(source, &output));
                    assert_eq!(
                        cmakefmt::format_source_ranges_with_registry(
                            &output,
                            &config,
                            CommandRegistry::builtins(),
                            &ranges
                        )
                        .unwrap(),
                        output
                    );
                }
            }
        }
    }
}

#[test]
fn attached_first_literal_normalizes_crlf_once() {
    for source in ["message(\"a\r\n  b\")\r\n", "message([=[a\r\n  b]=])\r\n"] {
        for line_ending in [
            cmakefmt::LineEnding::Auto,
            cmakefmt::LineEnding::Windows,
            cmakefmt::LineEnding::Unix,
        ] {
            for use_tabchars in [false, true] {
                let config = Config {
                    wrap_after_first_arg: true,
                    line_ending,
                    use_tabchars,
                    ..Config::default()
                };
                for ranges in [vec![], vec![std::ops::RangeInclusive::new(1, 1)]] {
                    let output = cmakefmt::format_source_ranges_with_registry(
                        source,
                        &config,
                        CommandRegistry::builtins(),
                        &ranges,
                    )
                    .unwrap();
                    assert!(!output.contains("\r\r"));
                    assert!(cmakefmt::semantic::semantic_equivalent(source, &output));
                    assert_eq!(
                        cmakefmt::format_source_ranges_with_registry(
                            &output,
                            &config,
                            CommandRegistry::builtins(),
                            &ranges
                        )
                        .unwrap(),
                        output
                    );
                    let expected = if line_ending == cmakefmt::LineEnding::Unix {
                        // Range formatting retains the command's original terminating newline.
                        if ranges.is_empty() {
                            source.replace("\r\n", "\n")
                        } else {
                            source.replacen("\r\n", "\n", 1)
                        }
                    } else {
                        source.to_owned()
                    };
                    assert_eq!(output, expected);
                }
            }
        }
    }
    let config = Config {
        wrap_after_first_arg: true,
        line_ending: cmakefmt::LineEnding::Windows,
        ..Config::default()
    };
    let output = format_source("message(\"a\r\n  b\")\r\n", &config).unwrap();
    insta::assert_snapshot!(output.replace('\r', "<CR>"), @r#"
    message("a<CR>
      b")<CR>
    "#);
}

#[test]
fn attached_first_literal_preserves_spaces_with_tabs() {
    let config = Config {
        use_tabchars: true,
        wrap_after_first_arg: true,
        ..Config::default()
    };
    let source = "message(\"a\n  b\")\n";
    let output = format_source(source, &config).unwrap();
    insta::assert_snapshot!(output, @r#"
    message("a
      b")
    "#);
    for source in [
        source,
        "message([=[a\n  b]=])\n",
        "set(\"a\n  b\" value)\n",
        "message(first \"a\n  b\")\n",
        "set(A [=[a\n  b]=])\n",
    ] {
        for align in [
            WrapAfterFirstArgAlign::UnderFirstArg,
            WrapAfterFirstArgAlign::DefaultIndent,
        ] {
            let config = Config {
                wrap_after_first_arg_align: align,
                ..config.clone()
            };
            for ranges in [vec![], vec![std::ops::RangeInclusive::new(1, 1)]] {
                let output = cmakefmt::format_source_ranges_with_registry(
                    source,
                    &config,
                    CommandRegistry::builtins(),
                    &ranges,
                )
                .unwrap();
                assert!(output.contains("a\n  b"));
                assert!(cmakefmt::semantic::semantic_equivalent(source, &output));
                assert_eq!(
                    cmakefmt::format_source_ranges_with_registry(
                        &output,
                        &config,
                        CommandRegistry::builtins(),
                        &ranges
                    )
                    .unwrap(),
                    output
                );
            }
        }
    }
}

#[test]
fn linebreak_layouts_issue_256() {
    let config = Config {
        line_width: 100,
        tab_size: 4,
        max_pargs_hwrap: 20,
        max_subgroups_hwrap: 3,
        dangle_parens: true,
        separate_fn_name_with_space: true,
        enable_markup: false,
        ..Config::default()
    };
    let custom = "get_version_from_git (fullversion STRIPPED stripped MAJOR MY_PROJECT_MAJOR_VERSION MINOR MY_PROJECT_MINOR_VERSION PATCH MY_PROJECT_PATCH_VERSION)\n";
    let paths = "${CMAKE_CURRENT_SOURCE_DIR}/src/foo/Bar.cpp ".repeat(8);
    let source = format!("{custom}\ntarget_sources(SharedCode INTERFACE {paths})\n");
    let output = format_source(&source, &config).unwrap();
    insta::assert_snapshot!(output);
    assert_eq!(format_source(&output, &config).unwrap(), output);
    assert!(cmakefmt::semantic::semantic_equivalent(&source, &output));
    assert!(output
        .lines()
        .all(|line| line.chars().count() <= config.line_width));

    let relaxed = Config {
        max_prefix_chars: 100,
        ..config.clone()
    };
    let hanging = format_source(custom, &relaxed).unwrap();
    assert!(hanging.starts_with("get_version_from_git (fullversion"));
    assert_eq!(format_source(&hanging, &relaxed).unwrap(), hanging);
    assert!(cmakefmt::semantic::semantic_equivalent(custom, &hanging));

    // A long name does not force an otherwise fitting call to wrap.
    assert_eq!(
        format_source("get_version_from_git(x)\n", &config).unwrap(),
        "get_version_from_git (x)\n"
    );
    for align in [
        ContinuationAlign::UnderFirstValue,
        ContinuationAlign::SameIndent,
    ] {
        for dangle_parens in [false, true] {
            let variant = Config {
                continuation_align: align,
                dangle_parens,
                ..config.clone()
            };
            let nested = format!("function(f)\n{source}endfunction()\n");
            let output = format_source(&nested, &variant).unwrap();
            assert!(output.contains("        INTERFACE ${"));
            let continuation = if align == ContinuationAlign::UnderFirstValue {
                "                  ${"
            } else {
                "        ${"
            };
            assert!(output.lines().any(|line| line.starts_with(continuation)));
            assert!(output
                .lines()
                .all(|line| line.chars().count() <= variant.line_width));
            assert_eq!(format_source(&output, &variant).unwrap(), output);
            assert!(cmakefmt::semantic::semantic_equivalent(&nested, &output));
        }
    }

    for threshold in [0, 6] {
        let limited = Config {
            max_pargs_hwrap: threshold,
            ..config.clone()
        };
        let output = format_source(&source, &limited).unwrap();
        assert!(!output.contains("INTERFACE ${"));
        assert_eq!(format_source(&output, &limited).unwrap(), output);
        assert!(cmakefmt::semantic::semantic_equivalent(&source, &output));
    }
}

#[test]
fn wrap_after_first_arg_takes_precedence_over_long_prefix() {
    let command = "get_version_from_git(fullversion STRIPPED stripped MAJOR MY_PROJECT_MAJOR_VERSION MINOR MY_PROJECT_MINOR_VERSION PATCH MY_PROJECT_PATCH_VERSION)\n";
    for (label, alignment) in [
        ("under_first_arg", WrapAfterFirstArgAlign::UnderFirstArg),
        ("default_indent", WrapAfterFirstArgAlign::DefaultIndent),
    ] {
        for nested in [false, true] {
            let source = if nested {
                format!("function(f)\n{command}endfunction()\n")
            } else {
                command.to_owned()
            };
            let config = Config {
                line_width: 100,
                tab_size: 4,
                max_pargs_hwrap: 20,
                max_prefix_chars: 10,
                wrap_after_first_arg: true,
                wrap_after_first_arg_align: alignment,
                separate_fn_name_with_space: true,
                dangle_parens: true,
                ..Config::default()
            };
            let output = format_source(&source, &config).unwrap();
            let scope = if nested { "nested" } else { "top_level" };
            insta::assert_snapshot!(format!("long_prefix_first_arg_{label}_{scope}"), output);
            assert!(output.contains("get_version_from_git (fullversion\n"));
            assert!(output
                .lines()
                .all(|line| line.chars().count() <= config.line_width));
            assert_eq!(format_source(&output, &config).unwrap(), output);
            assert!(cmakefmt::semantic::semantic_equivalent(&source, &output));

            // Per-command opt-in has the same precedence as the global option.
            let mut overridden = Config {
                wrap_after_first_arg: false,
                ..config.clone()
            };
            overridden.per_command_overrides.insert(
                "get_version_from_git".into(),
                PerCommandConfig {
                    wrap_after_first_arg: Some(true),
                    wrap_after_first_arg_align: Some(alignment),
                    ..PerCommandConfig::default()
                },
            );
            assert_eq!(format_source(&source, &overridden).unwrap(), output);

            // Without the opt-in, the prefix limit moves the first argument down.
            overridden.per_command_overrides.clear();
            let vertical = format_source(&source, &overridden).unwrap();
            assert!(vertical.contains("get_version_from_git (\n"));
            assert_eq!(format_source(&vertical, &overridden).unwrap(), vertical);
            assert!(cmakefmt::semantic::semantic_equivalent(&source, &vertical));
        }
    }
}

#[test]
fn hanging_keyword_continuation_keeps_equal_width_tokens_separate() {
    let source = "target_sources(lib INTERFACE aaaaaaaaaa bbbbbbbbbb cccccccccc dddddddddd)\n";
    let config = Config {
        line_width: 30,
        tab_size: 4,
        max_pargs_hwrap: 20,
        max_subgroups_hwrap: 3,
        continuation_align: ContinuationAlign::SameIndent,
        dangle_parens: true,
        ..Config::default()
    };
    let output = format_source(source, &config).unwrap();
    insta::assert_snapshot!(output);
    assert!(output.contains("bbbbbbbbbb cccccccccc"));
    assert!(cmakefmt::semantic::semantic_equivalent(source, &output));
    assert_eq!(format_source(&output, &config).unwrap(), output);
}

#[test]
fn hanging_keyword_reserves_space_for_closing_parenthesis() {
    let source = "target_sources(lib INTERFACE aaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbb cccccccccccccccc dddddddddddddddd)\n";
    let config = Config {
        line_width: 30,
        tab_size: 4,
        max_pargs_hwrap: 20,
        max_subgroups_hwrap: 3,
        dangle_parens: false,
        ..Config::default()
    };
    let output = format_source(source, &config).unwrap();
    insta::assert_snapshot!(output);
    assert!(output
        .lines()
        .all(|line| line.chars().count() <= config.line_width));
    assert!(cmakefmt::semantic::semantic_equivalent(source, &output));
    assert_eq!(format_source(&output, &config).unwrap(), output);
}

#[test]
fn long_prefix_allows_two_completed_rows_without_dangling_parenthesis() {
    let source = "get_version_from_git(fullversion STRIPPED stripped MAJOR MY_PROJECT_MAJOR_VERSION MINOR MY_PROJECT_MINOR_VERSION PATCH MY_PROJECT_PATCH_VERSION)\n";
    let config = Config {
        line_width: 100,
        tab_size: 4,
        max_pargs_hwrap: 20,
        separate_fn_name_with_space: true,
        dangle_parens: false,
        ..Config::default()
    };
    let output = format_source(source, &config).unwrap();
    insta::assert_snapshot!(output);
    assert_eq!(output.lines().count(), 2);
    assert!(output.starts_with("get_version_from_git (fullversion"));
    assert!(cmakefmt::semantic::semantic_equivalent(source, &output));
    assert_eq!(format_source(&output, &config).unwrap(), output);
}

#[test]
fn target_sources_grouped_hanging_wrap_issue_244() {
    let source = "target_sources (\n    StateLoader INTERFACE ${CMAKE_CURRENT_SOURCE_DIR}/src/acoustics/StateLoader.cpp\n                          ${CMAKE_CURRENT_SOURCE_DIR}/src/acoustics/StateLoader.hpp\n)\n";
    let config = Config {
        line_width: 100,
        tab_size: 4,
        max_pargs_hwrap: 20,
        max_subgroups_hwrap: 3,
        dangle_parens: true,
        separate_ctrl_name_with_space: true,
        separate_fn_name_with_space: true,
        enable_markup: false,
        ..Config::default()
    };
    let formatted = format_source(source, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    target_sources (
        StateLoader INTERFACE ${CMAKE_CURRENT_SOURCE_DIR}/src/acoustics/StateLoader.cpp
                              ${CMAKE_CURRENT_SOURCE_DIR}/src/acoustics/StateLoader.hpp
    )
    ");
    assert_eq!(format_source(&formatted, &config).unwrap(), formatted);
    assert!(cmakefmt::semantic::semantic_equivalent(source, &formatted));

    assert_eq!(Config::default().max_subgroups_hwrap, 0);
    let defaults = Config::from_yaml_str(
        "format:\n  line_width: 100\n  tab_size: 4\n  dangle_parens: true\n  separate_fn_name_with_space: true\n",
    ).unwrap();
    assert_eq!(defaults.max_subgroups_hwrap, 0);
    let vertical = format_source(source, &defaults).unwrap();
    insta::assert_snapshot!(vertical, @r"
    target_sources (
        StateLoader
        INTERFACE
            ${CMAKE_CURRENT_SOURCE_DIR}/src/acoustics/StateLoader.cpp
            ${CMAKE_CURRENT_SOURCE_DIR}/src/acoustics/StateLoader.hpp
    )
    ");
    assert_eq!(format_source(&vertical, &defaults).unwrap(), vertical);
    assert!(cmakefmt::semantic::semantic_equivalent(source, &vertical));

    for limit in [0, 1, 2, 3] {
        let mut limited = config.clone();
        limited.max_subgroups_hwrap = limit;
        let output = format_source(source, &limited).unwrap();
        assert_eq!(output == formatted, limit >= 2);
        assert_eq!(format_source(&output, &limited).unwrap(), output);
        assert!(cmakefmt::semantic::semantic_equivalent(source, &output));
    }

    let mut overridden = config.clone();
    overridden.max_subgroups_hwrap = 0;
    overridden.per_command_overrides.insert(
        "target_sources".into(),
        PerCommandConfig {
            max_subgroups_hwrap: Some(2),
            ..PerCommandConfig::default()
        },
    );
    assert_eq!(format_source(source, &overridden).unwrap(), formatted);

    overridden
        .per_command_overrides
        .get_mut("target_sources")
        .unwrap()
        .max_subgroups_hwrap = Some(0);
    assert_ne!(format_source(source, &overridden).unwrap(), formatted);

    let mut always_vertical = config.clone();
    always_vertical.always_wrap = vec!["target_sources".into()];
    let mut fewer_arguments = config.clone();
    fewer_arguments.max_pargs_hwrap = 1;
    let mut fewer_rows = config.clone();
    fewer_rows.max_lines_hwrap = 1;
    for limited in [always_vertical, fewer_arguments, fewer_rows] {
        let output = format_source(source, &limited).unwrap();
        assert!(!output.contains("StateLoader INTERFACE"));
        assert_eq!(format_source(&output, &limited).unwrap(), output);
        assert!(cmakefmt::semantic::semantic_equivalent(source, &output));
    }
}

#[test]
fn target_sources_file_sets_have_nested_lists() {
    let source = "target_sources(\n    my_lib\n    INTERFACE\n    FILE_SET\n        HEADERS\n        BASE_DIRS\n            dir1\n            dir2\n        FILES\n            file1\n            file2\n)\n";
    let config = Config {
        tab_size: 4,
        dangle_parens: true,
        always_wrap: vec!["target_sources".into()],
        max_pargs_hwrap: 0,
        ..Config::default()
    };
    let formatted = format_source(source, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    target_sources(
        my_lib
        INTERFACE
        FILE_SET HEADERS
            BASE_DIRS
                dir1
                dir2
            FILES
                file1
                file2
    )
    ");
    assert_eq!(format_source(&formatted, &config).unwrap(), formatted);
    assert!(cmakefmt::semantic::semantic_equivalent(source, &formatted));
}

#[test]
fn wrapped_file_set_keeps_nested_keywords_on_separate_lines() {
    let source = include_str!("fixtures/edge_cases/target_sources_file_set.cmake");
    let config = Config::from_yaml_str(
        "format:\n  line_width: 100\n  tab_size: 4\n  wrap_after_first_arg: true\n  wrap_after_first_arg_align: default-indent\n  continuation_align: same-indent\n",
    ).unwrap();
    let formatted = format_source(source, &config).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    function(f target)
        target_sources("${target}"
            PUBLIC
            FILE_SET HEADERS
                BASE_DIRS "${ARG_PUBLIC_HEADER_BASE_DIR}"
                FILES ${ARG_PUBLIC_HEADERS})
    endfunction()
    "#);
    assert_eq!(format_source(&formatted, &config).unwrap(), formatted);
    assert!(cmakefmt::semantic::semantic_equivalent(source, &formatted));

    let source = "target_sources(lib PUBLIC FILE_SET api TYPE HEADERS BASE_DIRS include FILES include/api.h FILE_SET modules TYPE CXX_MODULES FILES src/api.cppm)\n";
    for wrap_after_first_arg in [false, true] {
        let config = Config {
            wrap_after_first_arg,
            ..config.clone()
        };
        let formatted = format_source(source, &config).unwrap();
        assert!(formatted.contains("FILE_SET api\n"));
        assert!(formatted.contains("TYPE HEADERS\n"));
        assert!(formatted.contains("BASE_DIRS include\n"));
        assert!(formatted.contains("FILES include/api.h\n"));
        assert!(formatted.contains("FILE_SET modules\n"));
        assert_eq!(format_source(&formatted, &config).unwrap(), formatted);
        assert!(cmakefmt::semantic::semantic_equivalent(source, &formatted));
    }
}

#[test]
fn target_sources_file_sets_preserve_names_and_repeated_groups() {
    let source = "target_sources(lib PRIVATE source.cpp FILE_SET headers TYPE HEADERS BASE_DIRS include FILES include/a.h FILE_SET modules TYPE CXX_MODULES FILES src/a.cppm PUBLIC FILE_SET api TYPE HEADERS FILES include/api.h INTERFACE FILE_SET HEADERS FILES include/interface.h)\n";
    for autosort in [false, true] {
        let config = Config {
            line_width: 40,
            always_wrap: vec!["target_sources".into()],
            max_pargs_hwrap: 0,
            autosort,
            ..Config::default()
        };
        let formatted = format_source(source, &config).unwrap();
        assert!(formatted.contains("FILE_SET headers\n"));
        assert!(formatted.contains("FILE_SET modules\n"));
        assert!(formatted.contains("FILE_SET api\n"));
        assert!(formatted.contains("TYPE HEADERS\n"));
        assert!(formatted.contains("TYPE CXX_MODULES\n"));
        assert_eq!(format_source(&formatted, &config).unwrap(), formatted);
        assert!(cmakefmt::semantic::semantic_equivalent(source, &formatted));
    }
}

#[test]
fn target_sources_ordinary_lists_and_inline_file_sets_still_fit() {
    for source in [
        "target_sources(lib PRIVATE a.cpp b.cpp PUBLIC api.cpp INTERFACE header.h)\n",
        "target_sources(lib PUBLIC FILE_SET HEADERS FILES a.h b.h)\n",
        "target_sources(lib PRIVATE TYPE BASE_DIRS FILES)\n",
    ] {
        assert_eq!(format_source(source, &Config::default()).unwrap(), source);
    }
}

#[test]
fn target_sources_file_set_comments_and_keyword_values_round_trip() {
    let source = "target_sources(lib PUBLIC FILE_SET # set name follows\n headers TYPE HEADERS BASE_DIRS # directories\n include # keep this directory\n generated FILES include/a.h # public header\n generated/b.h PRIVATE FILE_SET private_headers TYPE HEADERS FILES src/private.h)\n";
    for tab_size in [2, 4] {
        let config = Config {
            tab_size,
            use_tabchars: tab_size == 4,
            always_wrap: vec!["target_sources".into()],
            max_pargs_hwrap: 0,
            ..Config::default()
        };
        let formatted = format_source(source, &config).unwrap();
        assert_eq!(format_source(&formatted, &config).unwrap(), formatted);
        assert!(cmakefmt::semantic::semantic_equivalent(source, &formatted));
    }
}

#[test]
fn fetchcontent_find_package_args_are_not_autosorted() {
    let source = "fetchcontent_declare(GTest GIT_REPOSITORY https://example.invalid/gtest.git FIND_PACKAGE_ARGS NAMES GTest)\n";
    for line_width in [40, 120] {
        let config = Config {
            enable_sort: true,
            autosort: true,
            line_width,
            ..Config::default()
        };
        let formatted = format_source(source, &config).unwrap();
        assert!(formatted.contains("NAMES GTest"));
        assert_eq!(format_source(&formatted, &config).unwrap(), formatted);
        assert!(cmakefmt::semantic::semantic_equivalent(source, &formatted));
        if line_width == 120 {
            insta::assert_snapshot!(formatted, @"fetchcontent_declare(GTest GIT_REPOSITORY https://example.invalid/gtest.git FIND_PACKAGE_ARGS NAMES GTest)");
        }
    }
}

#[test]
fn add_subdirectory_source_directory_is_not_a_flag() {
    let config = Config {
        keyword_case: CaseStyle::Upper,
        ..Config::default()
    };
    let formatted = format_source("add_subdirectory(system)\n", &config).unwrap();
    insta::assert_snapshot!(formatted, @"add_subdirectory(system)");
    for source in [
        "add_subdirectory(exclude_from_all)\n",
        "add_subdirectory(system binary SYSTEM EXCLUDE_FROM_ALL)\n",
        "add_subdirectory(\n# source directory\nsystem SYSTEM)\n",
    ] {
        let formatted = format_source(source, &config).unwrap();
        assert!(formatted.contains(if source.contains("exclude_from_all") {
            "exclude_from_all"
        } else {
            "system"
        }));
        assert_eq!(format_source(&formatted, &config).unwrap(), formatted);
        assert!(cmakefmt::semantic::semantic_equivalent(source, &formatted));
    }
    assert!(!cmakefmt::semantic::semantic_equivalent(
        "add_subdirectory(system)\n",
        "add_subdirectory(SYSTEM)\n"
    ));
}

#[test]
fn empty_input_formats_to_empty() {
    assert_eq!(format_source("", &Config::default()).unwrap(), "");
}

#[test]
fn command_with_no_arguments() {
    let src = "message()\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @"message()");
}

#[test]
fn string_with_special_characters() {
    let src = "set(VAR \"hello !@#$%^&*()\")\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r#"set(VAR "hello !@#$%^&*()")"#);
}

#[test]
fn deeply_nested_blocks() {
    let src = "if(A)\n  if(B)\n    if(C)\n      message(deep)\n    endif()\n  endif()\nendif()\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    // Should preserve nesting structure
    assert!(formatted.contains("message(deep)"));
    assert_eq!(
        formatted.lines().filter(|l| l.contains("endif()")).count(),
        3
    );
}

#[test]
fn cmake_minimum_required_with_fatal_error() {
    let src = "cmake_minimum_required(VERSION 3.20 FATAL_ERROR)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @"cmake_minimum_required(VERSION 3.20 FATAL_ERROR)");
}

#[test]
fn file_with_only_comments_parses_successfully() {
    let src = "# first comment\n# second comment\n# third comment\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @"
    # first comment
    # second comment
    # third comment
    ");
}

#[test]
fn bracket_argument_with_special_chars() {
    let src = "set(VAR [==[value with special chars: !@#$%^&*()]==])\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    // Bracket arguments force multiline layout
    assert!(formatted.contains("VAR"));
    assert!(formatted.contains("[==[value with special chars: !@#$%^&*()]==]"));
}

// --- formatter/node.rs coverage tests ---

#[test]
fn max_rows_cmdline_one_forces_vertical() {
    // max_rows_cmdline=1: hanging wrap that produces more than 1 row is rejected
    // → falls back to vertical layout.
    // set() has wrap_after_first_arg=true in the builtin spec, so the
    // variable name stays on the set( line even in vertical mode.
    let src = "set(AVERYLONG_VAR_NAME_HERE B C D E F)\n";
    let config = Config {
        max_rows_cmdline: 1,
        line_width: 35,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    let first_line = formatted.lines().next().unwrap();
    assert_eq!(
        first_line, "set(AVERYLONG_VAR_NAME_HERE",
        "expected variable name on set( line, got:\n{formatted}"
    );
}

#[test]
fn max_subgroups_hwrap_zero_forces_vertical() {
    // Both layouts wrap the command, but only the grouped layout keeps the
    // target and PUBLIC on the same line.
    let src = "target_link_libraries(mylib PUBLIC foo bar baz qux quux)\n";
    let config = Config {
        max_subgroups_hwrap: 0,
        line_width: 40,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    assert!(formatted.contains("\n  mylib\n  PUBLIC"));
    let grouped = format_source(
        src,
        &Config {
            max_subgroups_hwrap: 2,
            ..config
        },
    )
    .unwrap();
    assert!(grouped.contains("\n  mylib PUBLIC"));
}

#[test]
fn dangle_align_close() {
    let src = "target_link_libraries(mylib PUBLIC foo bar baz qux quux corge grault garply)\n";
    let config = Config {
        line_width: 40,
        dangle_parens: true,
        dangle_align: DangleAlign::Close,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    let last = formatted.lines().last().unwrap();
    // Close alignment: ) at current indentation level (0 indent = column 0)
    assert_eq!(
        last.trim_start(),
        ")",
        "expected dangling ) with Close alignment, got last line: {last:?}"
    );
}

#[test]
fn separate_ctrl_name_with_space_formats_if() {
    let src = "if(TRUE)\nmessage(ok)\nendif()\n";
    let config = Config {
        separate_ctrl_name_with_space: true,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    assert!(
        formatted.contains("if (TRUE)"),
        "expected 'if (TRUE)' in output, got:\n{formatted}"
    );
    assert!(
        formatted.contains("endif ()"),
        "expected 'endif ()' in output, got:\n{formatted}"
    );
}

#[test]
fn control_spacing_formats_function_definition() {
    let src = "function(my_func ARG1)\nmessage(${ARG1})\nendfunction()\n";
    let config = Config {
        separate_ctrl_name_with_space: true,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    assert!(
        formatted.contains("function (my_func"),
        "expected 'function (my_func' in output, got:\n{formatted}"
    );
    assert!(
        formatted.contains("endfunction ()"),
        "expected 'endfunction ()' in output, got:\n{formatted}"
    );
}

#[test]
fn canonicalize_hashrulers_false_preserves_ruler() {
    let src = "# -----  uneven ruler  -----\nmessage(ok)\n";
    let config = Config {
        canonicalize_hashrulers: false,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    assert!(
        formatted.contains("# -----"),
        "expected ruler to be preserved, got:\n{formatted}"
    );
}

#[test]
fn short_hashruler_not_canonicalized() {
    let src = "# ---\nmessage(ok)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    // default hashruler_min_length=10; "---" (3 chars) is below threshold
    // → preserved as-is, not treated as a ruler
    assert!(
        formatted.contains("# ---"),
        "short ruler should be preserved as-is, got:\n{formatted}"
    );
}

// --- Comment tests ---

#[test]
fn standalone_line_comment() {
    let src = "# this is a comment\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @"# this is a comment");
}

#[test]
fn standalone_line_comment_reflows_when_enabled() {
    let src = "# This is a very long comment that should be wrapped when comment reflow is enabled for the formatter.\n";
    let config = Config {
        line_width: 50,
        enable_markup: true,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @"
    # This is a very long comment that should be
    # wrapped when comment reflow is enabled for the
    # formatter.
    ");
}

#[test]
fn standalone_empty_comment() {
    let src = "#\nmessage(hello)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @"
    #
    message(hello)
    ");
}

#[test]
fn trailing_comment_on_command() {
    let src = "message(STATUS \"hello\") # trailing\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r#"message(STATUS "hello") # trailing"#);
}

#[test]
fn comment_before_command() {
    let src = "# set the version\ncmake_minimum_required(VERSION 3.20)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @"
    # set the version
    cmake_minimum_required(VERSION 3.20)
    ");
}

#[test]
fn multiple_consecutive_comments() {
    let src = "# line one\n# line two\n# line three\nmessage(hello)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @"
    # line one
    # line two
    # line three
    message(hello)
    ");
}

#[test]
fn inline_comment_between_arguments() {
    let src = "target_sources(foo\n  PRIVATE\n    a.cc # keep this\n    b.cc\n)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @"
    target_sources(
      foo
      PRIVATE
        a.cc # keep this
        b.cc)
    ");
}

#[test]
fn inline_bracket_comment_between_arguments() {
    let src = "message(\"First\" #[[inline comment]] \"Second\")\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    message(
      "First" #[[inline comment]]
      "Second")
    "#);
}

#[test]
fn standalone_bracket_comment() {
    let src = "#[[ this is a bracket comment ]]\nmessage(hello)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @"
    #[[ this is a bracket comment ]]
    message(hello)
    ");
}

#[test]
fn comment_separated_by_blank_lines() {
    let src = "message(a)\n\n# between\n\nmessage(b)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @"
    message(a)

    # between

    message(b)
    ");
}

#[test]
fn cmakefmt_off_on_preserves_disabled_region() {
    let src = "set(  BEFORE  value )\n# cmakefmt: off\nset(   BROKEN    value )\nthis is not valid cmake\n# cmakefmt: on\nset(  AFTER  value )\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    set(BEFORE value)
    # cmakefmt: off
    set(   BROKEN    value )
    this is not valid cmake
    # cmakefmt: on
    set(AFTER value)
    "#);
}

#[test]
fn cmake_format_off_on_alias_preserves_disabled_region() {
    let src = "set(  BEFORE  value )\n# cmake-format: off\nset(   BROKEN    value )\n# cmake-format: on\nset(  AFTER  value )\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    set(BEFORE value)
    # cmake-format: off
    set(   BROKEN    value )
    # cmake-format: on
    set(AFTER value)
    "#);
}

#[test]
fn fmt_off_on_alias_preserves_disabled_region() {
    let src = "set(  BEFORE  value )\n# fmt: off\nset(   BROKEN    value )\n# fmt: on\nset(  AFTER  value )\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    set(BEFORE value)
    # fmt: off
    set(   BROKEN    value )
    # fmt: on
    set(AFTER value)
    "#);
}

#[test]
fn cmakefmt_off_without_on_preserves_rest_of_file() {
    let src = "set(  BEFORE  value )\n# cmakefmt: off\nset(   BROKEN    value )\nthis is not valid cmake\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    set(BEFORE value)
    # cmakefmt: off
    set(   BROKEN    value )
    this is not valid cmake
    "#);
}

#[test]
fn cmake_format_off_without_on_preserves_rest_of_file() {
    let src = "set(  BEFORE  value )\n# cmake-format: off\nset(   BROKEN    value )\nthis is not valid cmake\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    set(BEFORE value)
    # cmake-format: off
    set(   BROKEN    value )
    this is not valid cmake
    "#);
}

#[test]
fn fmt_off_without_on_preserves_rest_of_file() {
    let src =
        "set(  BEFORE  value )\n# fmt: off\nset(   BROKEN    value )\nthis is not valid cmake\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    set(BEFORE value)
    # fmt: off
    set(   BROKEN    value )
    this is not valid cmake
    "#);
}

#[test]
fn fence_region_preserves_contents_verbatim() {
    let src = "set(  BEFORE  value )\n# ~~~\nset(   BROKEN    value )\nif(  BROKEN )\nmessage( STATUS   \"x\" )\n# ~~~\nset(  AFTER  value )\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    set(BEFORE value)
    # ~~~
    set(   BROKEN    value )
    if(  BROKEN )
    message( STATUS   "x" )
    # ~~~
    set(AFTER value)
    "#);
}

// --- Existing tests ---

#[test]
fn wraps_keyword_sections() {
    let src = "target_link_libraries(cmakefmt PUBLIC fmt::fmt another::very_long_dependency_name PRIVATE helper::runtime_support)\n";
    let config = Config {
        line_width: 48,
        ..Config::default()
    };

    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @"
    target_link_libraries(
      cmakefmt
      PUBLIC
        fmt::fmt another::very_long_dependency_name
      PRIVATE helper::runtime_support)
    ");
}

#[test]
fn discriminated_commands_use_selected_form() {
    let src = "install(TARGETS cmakefmt helper RUNTIME DESTINATION bin LIBRARY DESTINATION lib ARCHIVE DESTINATION lib/static)\n";
    let config = Config {
        line_width: 52,
        ..Config::default()
    };

    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @"
    install(
      TARGETS cmakefmt helper
      RUNTIME DESTINATION bin
      LIBRARY DESTINATION lib
      ARCHIVE DESTINATION lib/static)
    ");
}

#[test]
fn install_targets_recognizes_export_and_includes_sections() {
    let src = "install(TARGETS ${NLOHMANN_JSON_TARGET_NAME} EXPORT ${NLOHMANN_JSON_TARGETS_EXPORT_NAME} INCLUDES DESTINATION ${NLOHMANN_JSON_INCLUDE_INSTALL_DIR})\n";
    let formatted = format_source(src, &Config::default()).unwrap();

    insta::assert_snapshot!(formatted, @r#"
    install(
      TARGETS ${NLOHMANN_JSON_TARGET_NAME}
      EXPORT ${NLOHMANN_JSON_TARGETS_EXPORT_NAME}
      INCLUDES DESTINATION ${NLOHMANN_JSON_INCLUDE_INSTALL_DIR})
    "#);
}

#[test]
fn install_targets_subkwarg_value_does_not_collide_with_ancestor_kwarg() {
    // `COMPONENT Runtime` inside the RUNTIME artifact-kind subgroup must
    // keep `Runtime` as the COMPONENT value, not re-open a RUNTIME section.
    let src = "install(TARGETS myExe mySharedLib myStaticLib RUNTIME COMPONENT Runtime LIBRARY COMPONENT Runtime NAMELINK_COMPONENT Development ARCHIVE COMPONENT Development DESTINATION lib/static FILE_SET HEADERS COMPONENT Development)\n";
    let formatted = format_source(src, &Config::default()).unwrap();

    insta::assert_snapshot!(formatted, @r"
    install(
      TARGETS myExe mySharedLib myStaticLib
      RUNTIME COMPONENT Runtime
      LIBRARY COMPONENT Runtime NAMELINK_COMPONENT Development
      ARCHIVE COMPONENT Development DESTINATION lib/static
      FILE_SET HEADERS COMPONENT Development)
    ");
}

#[test]
fn install_targets_pair_aware_wrap_at_narrow_width() {
    // At a narrow width the LIBRARY / ARCHIVE sections must wrap with
    // each nested subkwarg (+ its value) on its own line, not split
    // arbitrarily by token count.
    let src = "install(TARGETS myExe mySharedLib myStaticLib RUNTIME COMPONENT Runtime LIBRARY COMPONENT Runtime NAMELINK_COMPONENT Development ARCHIVE COMPONENT Development DESTINATION lib/static FILE_SET HEADERS COMPONENT Development)\n";
    let config = Config {
        line_width: 50,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r"
    install(
      TARGETS myExe mySharedLib myStaticLib
      RUNTIME COMPONENT Runtime
      LIBRARY
        COMPONENT Runtime
        NAMELINK_COMPONENT Development
      ARCHIVE
        COMPONENT Development
        DESTINATION lib/static
      FILE_SET HEADERS COMPONENT Development)
    ");
}

#[test]
fn install_targets_playground_preset_keeps_artifact_subkwargs_grouped() {
    let src = "\
cmake_minimum_required(VERSION 3.25)
project(InstallDemo LANGUAGES CXX)

add_library(widget SHARED src/widget.cpp src/platform.cpp)

install(TARGETS widget EXPORT WidgetTargets
  RUNTIME DESTINATION bin COMPONENT Runtime
  LIBRARY DESTINATION lib COMPONENT Runtime NAMELINK_COMPONENT Development
  ARCHIVE DESTINATION lib COMPONENT Development
  PUBLIC_HEADER DESTINATION include/widget COMPONENT Development
  FILE_SET HEADERS DESTINATION include/widget COMPONENT Development
)
";
    let formatted = format_source(src, &Config::default()).unwrap();

    insta::assert_snapshot!(formatted, @r"
    cmake_minimum_required(VERSION 3.25)
    project(InstallDemo LANGUAGES CXX)

    add_library(widget SHARED src/widget.cpp src/platform.cpp)

    install(
      TARGETS widget
      EXPORT WidgetTargets
      RUNTIME DESTINATION bin COMPONENT Runtime
      LIBRARY DESTINATION lib COMPONENT Runtime NAMELINK_COMPONENT Development
      ARCHIVE DESTINATION lib COMPONENT Development
      PUBLIC_HEADER DESTINATION include/widget COMPONENT Development
      FILE_SET HEADERS DESTINATION include/widget COMPONENT Development)
    ");
}

#[test]
fn playground_preset_long_standalone_comment_reflows() {
    // A long standalone `#` comment above a command reflows to fit
    // `line_width` under the default markup-enabled config. Comment
    // content before vs after is identical modulo wrapping.
    let src = "\
# Project-level note that is intentionally long enough to reflow when markup handling is enabled and the configured line width is tight.
cmake_minimum_required(VERSION 3.20)
";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r"
    # Project-level note that is intentionally long enough to reflow when markup
    # handling is enabled and the configured line width is tight.
    cmake_minimum_required(VERSION 3.20)
    ");
}

#[test]
fn playground_preset_bracket_comment_stays_attached_to_following_command() {
    // `#[=[ ... ]=]` bracket comments are preserved verbatim
    // (no reflow, no indentation change) and remain attached to
    // the command they precede.
    let src = "\
#[=[
This bracket comment should stay attached to the following target.
]=]
add_library(commented src/main.cpp src/detail.cpp)
";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r"
    #[=[
    This bracket comment should stay attached to the following target.
    ]=]
    add_library(commented src/main.cpp src/detail.cpp)
    ");
}

#[test]
fn playground_preset_long_trailing_comment_wraps_under_comment_column() {
    // A trailing `# …` comment on a command line that's already wide
    // wraps onto continuation lines aligned to the column the first
    // `#` occupied.
    let src = "add_library(commented src/main.cpp src/detail.cpp) # trailing note that will wrap under the comment column\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r"
    add_library(commented src/main.cpp src/detail.cpp) # trailing note that will
                                                       # wrap under the comment
                                                       # column
    ");
}

#[test]
fn playground_preset_cmakefmt_off_block_preserves_source_verbatim() {
    // `# cmakefmt: off` / `# cmakefmt: on` brackets a region that the
    // formatter must emit byte-identical to the source — including
    // any internal indentation or spacing the user chose.
    let src = "\
# cmakefmt: off
set(KEEP_THIS   exactly    as-written)
# cmakefmt: on
";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r"
    # cmakefmt: off
    set(KEEP_THIS   exactly    as-written)
    # cmakefmt: on
    ");
}

#[test]
fn playground_preset_hash_banner_is_preserved_verbatim() {
    // Lines composed entirely of `#` characters are decorative
    // banners and must be preserved verbatim — not reflowed and not
    // collapsed to a single `#`. (Regression coverage for the bug
    // fixed in v1.4.3.)
    let src = "\
########################################
# Generated sources
########################################
target_sources(commented PRIVATE generated/a.cpp generated/b.cpp)
";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r"
    ########################################
    # Generated sources
    ########################################
    target_sources(commented PRIVATE generated/a.cpp generated/b.cpp)
    ");
}

#[test]
fn wrapping_playground_preset_shows_default_wrap_behavior() {
    let src = "\
cmake_minimum_required(VERSION 3.24)
project(WrapDemo)

target_link_libraries(wrapdemo
  PUBLIC Boost::filesystem Boost::system fmt::fmt spdlog::spdlog range-v3::range-v3
  PRIVATE project_warnings project_options vendor::long_dependency_name
)

set_property(TARGET wrapdemo PROPERTY
  INTERFACE_COMPILE_FEATURES cxx_std_20 cxx_constexpr cxx_lambdas cxx_variadic_templates)
";
    let formatted = format_source(src, &Config::default()).unwrap();

    insta::assert_snapshot!(formatted, @r"
    cmake_minimum_required(VERSION 3.24)
    project(WrapDemo)

    target_link_libraries(
      wrapdemo
      PUBLIC
        Boost::filesystem Boost::system fmt::fmt spdlog::spdlog range-v3::range-v3
      PRIVATE project_warnings project_options vendor::long_dependency_name)

    set_property(
      TARGET wrapdemo
      PROPERTY
        INTERFACE_COMPILE_FEATURES cxx_std_20 cxx_constexpr cxx_lambdas
        cxx_variadic_templates)
    ");
}

#[test]
fn wide_config_playground_preset_keeps_wrapping_example_more_compact() {
    let src = "\
cmake_minimum_required(VERSION 3.24)
project(WrapDemo)

target_link_libraries(wrapdemo
  PUBLIC Boost::filesystem Boost::system fmt::fmt spdlog::spdlog range-v3::range-v3
  PRIVATE project_warnings project_options vendor::long_dependency_name
)

set_property(TARGET wrapdemo PROPERTY
  INTERFACE_COMPILE_FEATURES cxx_std_20 cxx_constexpr cxx_lambdas cxx_variadic_templates)
";
    let config = Config {
        line_width: 100,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r"
    cmake_minimum_required(VERSION 3.24)
    project(WrapDemo)

    target_link_libraries(
      wrapdemo
      PUBLIC Boost::filesystem Boost::system fmt::fmt spdlog::spdlog range-v3::range-v3
      PRIVATE project_warnings project_options vendor::long_dependency_name)

    set_property(
      TARGET wrapdemo
      PROPERTY INTERFACE_COMPILE_FEATURES cxx_std_20 cxx_constexpr cxx_lambdas cxx_variadic_templates)
    ");
}

#[test]
fn cmake_format_config_playground_preset_dangles_wrapped_parens() {
    let src = "\
cmake_minimum_required(VERSION 3.24)
project(WrapDemo)

target_link_libraries(wrapdemo
  PUBLIC Boost::filesystem Boost::system fmt::fmt spdlog::spdlog range-v3::range-v3
  PRIVATE project_warnings project_options vendor::long_dependency_name
)

set_property(TARGET wrapdemo PROPERTY
  INTERFACE_COMPILE_FEATURES cxx_std_20 cxx_constexpr cxx_lambdas cxx_variadic_templates)
";
    let config = Config {
        continuation_align: ContinuationAlign::UnderFirstValue,
        dangle_parens: true,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r"
    cmake_minimum_required(VERSION 3.24)
    project(WrapDemo)

    target_link_libraries(
      wrapdemo
      PUBLIC
        Boost::filesystem Boost::system fmt::fmt spdlog::spdlog range-v3::range-v3
      PRIVATE project_warnings project_options vendor::long_dependency_name
    )

    set_property(
      TARGET wrapdemo
      PROPERTY
        INTERFACE_COMPILE_FEATURES cxx_std_20 cxx_constexpr cxx_lambdas
        cxx_variadic_templates
    )
    ");
}

#[test]
fn custom_command_config_playground_preset_groups_project_command_kwargs() {
    let src = "\
CMAKE_MINIMUM_REQUIRED(VERSION 3.20)
PROJECT(MyProject LANGUAGES CXX)

find_package(Boost REQUIRED COMPONENTS filesystem system)

add_library(mylib STATIC
  src/main.cpp
  src/utils.cpp
  src/helper.cpp
)

target_link_libraries(mylib PUBLIC Boost::filesystem Boost::system)
target_include_directories(mylib PUBLIC ${CMAKE_CURRENT_SOURCE_DIR}/include)

# Custom function defined by the project
my_add_test(
  NAME mylib_test
  SOURCES tests/test_main.cpp tests/test_utils.cpp
  LIBRARIES mylib
  TIMEOUT 30
  VERBOSE
)

if(BUILD_TESTING)
  enable_testing()
  add_test(NAME integration COMMAND mylib_test --verbose)
endif()
";
    let mut registry = CommandRegistry::load().unwrap();
    registry
        .merge_yaml_overrides(
            "\
commands:
  my_add_test:
    pargs: 0
    flags:
      - VERBOSE
    kwargs:
      NAME:
        nargs: 1
      SOURCES:
        nargs: \"+\"
      LIBRARIES:
        nargs: \"+\"
      TIMEOUT:
        nargs: 1
",
        )
        .unwrap();
    let formatted = format_source_with_registry(src, &Config::default(), &registry).unwrap();

    insta::assert_snapshot!(formatted, @r"
    cmake_minimum_required(VERSION 3.20)
    project(MyProject LANGUAGES CXX)

    find_package(Boost REQUIRED COMPONENTS filesystem system)

    add_library(mylib STATIC src/main.cpp src/utils.cpp src/helper.cpp)

    target_link_libraries(mylib PUBLIC Boost::filesystem Boost::system)
    target_include_directories(mylib PUBLIC ${CMAKE_CURRENT_SOURCE_DIR}/include)

    # Custom function defined by the project
    my_add_test(
      NAME mylib_test
      SOURCES tests/test_main.cpp tests/test_utils.cpp
      LIBRARIES mylib
      TIMEOUT 30
      VERBOSE)

    if(BUILD_TESTING)
      enable_testing()
      add_test(NAME integration COMMAND mylib_test --verbose)
    endif()
    ");
}

#[test]
fn install_targets_three_nested_subkwargs_wrap_vertically() {
    // With three subkwargs in a single artifact-kind subgroup, at a width
    // that cannot fit them all inline, each pair lands on its own line.
    let src = "install(TARGETS foo LIBRARY COMPONENT Runtime NAMELINK_COMPONENT Development DESTINATION lib CONFIGURATIONS Release)\n";
    let config = Config {
        line_width: 40,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r"
    install(
      TARGETS foo
      LIBRARY
        COMPONENT Runtime
        NAMELINK_COMPONENT Development
        DESTINATION lib
        CONFIGURATIONS Release)
    ");
}

#[test]
fn install_targets_file_set_with_positional_set_name_and_subkwargs() {
    // FILE_SET has nargs=1 (set name) plus nested subkwargs. The set
    // name must stay attached to FILE_SET and COMPONENT's value must
    // not be reinterpreted.
    let src = "install(TARGETS foo FILE_SET HEADERS DESTINATION include COMPONENT Development CONFIGURATIONS Release)\n";
    let config = Config {
        line_width: 40,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r"
    install(
      TARGETS foo
      FILE_SET HEADERS
        DESTINATION include
        COMPONENT Development
        CONFIGURATIONS Release)
    ");
}

#[test]
fn install_directory_pattern_subgroup_fits_inline_at_default_width() {
    // When the entire PATTERN subgroup (positional + subkwarg + values)
    // fits within the line-width budget, the formatter keeps it on a
    // single line rather than forcing a vertical split.
    let src = "install(DIRECTORY src/ DESTINATION include PATTERN *.internal EXCLUDE PATTERN *.h PERMISSIONS OWNER_READ OWNER_WRITE)\n";
    let formatted = format_source(src, &Config::default()).unwrap();

    insta::assert_snapshot!(formatted, @r"
    install(
      DIRECTORY src/
      DESTINATION include
      PATTERN *.internal EXCLUDE
      PATTERN *.h PERMISSIONS OWNER_READ OWNER_WRITE)
    ");
}

#[test]
fn install_directory_pattern_subgroup_pairs_exclude_and_permissions() {
    // PATTERN takes nargs=1 (the glob) and accepts nested EXCLUDE flag
    // plus PERMISSIONS subkwarg. Both must stay grouped under PATTERN.
    let src = "install(DIRECTORY src/ DESTINATION include PATTERN *.internal EXCLUDE PATTERN *.h PERMISSIONS OWNER_READ OWNER_WRITE)\n";
    let config = Config {
        line_width: 45,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r"
    install(
      DIRECTORY src/
      DESTINATION include
      PATTERN *.internal EXCLUDE
      PATTERN *.h
        PERMISSIONS OWNER_READ OWNER_WRITE)
    ");
}

#[test]
fn install_directory_pattern_permissions_values_wrap_within_subgroup() {
    // When PERMISSIONS has enough values to overflow line-width, the
    // continuation stays within the PATTERN subgroup — the values do
    // not escape back to the outer DIRECTORY level and PERMISSIONS
    // stays grouped with PATTERN. Under the default
    // `continuation_align = UnderFirstValue`, the continuation
    // aligns under OWNER_EXECUTE's column.
    let src = "install(DIRECTORY src/ DESTINATION include PATTERN *.internal EXCLUDE PATTERN *.h PERMISSIONS OWNER_EXECUTE OWNER_WRITE OWNER_READ GROUP_EXECUTE GROUP_READ)\n";
    let config = Config {
        line_width: 60,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r"
    install(
      DIRECTORY src/
      DESTINATION include
      PATTERN *.internal EXCLUDE
      PATTERN *.h
        PERMISSIONS OWNER_EXECUTE OWNER_WRITE OWNER_READ
                    GROUP_EXECUTE GROUP_READ)
    ");
}

#[test]
fn install_targets_one_or_more_kwarg_value_does_not_collide_with_kwarg_name() {
    // CONFIGURATIONS has nargs="+" (OneOrMore). Its first value must be
    // force-consumed even when that value spells a kwarg name like
    // `Runtime` — otherwise the config name gets reinterpreted as the
    // RUNTIME artifact-kind subgroup.
    let src = "install(TARGETS foo CONFIGURATIONS Runtime COMPONENT dev)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(
        formatted,
        @"install(TARGETS foo CONFIGURATIONS Runtime COMPONENT dev)"
    );
}

#[test]
fn grouped_writer_does_not_count_comments_toward_subkwarg_nargs() {
    // An inline comment between a nested subkwarg and its value must
    // not be counted as the value — the real value (`Runtime`) must
    // stay grouped with COMPONENT so a following sibling subkwarg
    // (`DESTINATION lib`) opens its own group.
    let src =
        "install(TARGETS foo LIBRARY COMPONENT # component name\n  Runtime DESTINATION lib)\n";
    let config = Config {
        line_width: 40,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r"
    install(
      TARGETS foo
      LIBRARY
        COMPONENT # component name
                  Runtime
        DESTINATION lib)
    ");
}

#[test]
fn continuation_align_default_hangs_under_first_value() {
    // Default continuation_align mode: wrap lines of a subkwarg
    // group land under the column of the first value after the
    // subkwarg (cmake-format's hanging-indent style).
    let src = "install(DIRECTORY src/ DESTINATION include PATTERN *.internal EXCLUDE PATTERN *.h PERMISSIONS OWNER_EXECUTE OWNER_WRITE OWNER_READ GROUP_EXECUTE GROUP_READ)\n";
    let config = Config {
        line_width: 60,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r"
    install(
      DIRECTORY src/
      DESTINATION include
      PATTERN *.internal EXCLUDE
      PATTERN *.h
        PERMISSIONS OWNER_EXECUTE OWNER_WRITE OWNER_READ
                    GROUP_EXECUTE GROUP_READ)
    ");
}

#[test]
fn continuation_align_same_indent_wraps_at_subkwarg_indent() {
    // Opt-in continuation_align = SameIndent: wrap lines of a
    // subkwarg group land at the subkwarg's own indent. Consistent
    // with how the rest of the formatter wraps flat-list sections.
    let src = "install(DIRECTORY src/ DESTINATION include PATTERN *.internal EXCLUDE PATTERN *.h PERMISSIONS OWNER_EXECUTE OWNER_WRITE OWNER_READ GROUP_EXECUTE GROUP_READ)\n";
    let config = Config {
        line_width: 60,
        continuation_align: ContinuationAlign::SameIndent,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r"
    install(
      DIRECTORY src/
      DESTINATION include
      PATTERN *.internal EXCLUDE
      PATTERN *.h
        PERMISSIONS OWNER_EXECUTE OWNER_WRITE OWNER_READ
        GROUP_EXECUTE GROUP_READ)
    ");
}

#[test]
fn continuation_align_does_not_affect_inline_fits() {
    // When the group fits on one line, the continuation indent has
    // no effect — both modes produce identical output.
    let src = "install(TARGETS foo LIBRARY COMPONENT Runtime NAMELINK_COMPONENT Development)\n";
    for align in [
        ContinuationAlign::SameIndent,
        ContinuationAlign::UnderFirstValue,
    ] {
        let config = Config {
            continuation_align: align,
            ..Config::default()
        };
        let formatted = format_source(src, &config).unwrap();
        assert_eq!(
            formatted,
            "install(TARGETS foo LIBRARY COMPONENT Runtime NAMELINK_COMPONENT Development)\n",
            "unexpected output for {align:?}:\n{formatted}"
        );
    }
}

#[test]
fn wrap_after_first_arg_align_default_aligns_under_first_arg() {
    // Default mode: the first argument stays on the command line and
    // everything after it aligns under that argument, i.e. just past
    // the opening paren. This is the layout wrap_after_first_arg has
    // always produced.
    let src =
        "target_compile_definitions(mylib INTERFACE USING_DLL COMMON_USING_DLL EXTRA_DEFINE)\n";
    let config = Config {
        line_width: 50,
        wrap_after_first_arg: true,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r"
    target_compile_definitions(mylib
                               INTERFACE
                                 USING_DLL
                                 COMMON_USING_DLL
                                 EXTRA_DEFINE)
    ");
}

#[test]
fn wrap_after_first_arg_align_default_indent_uses_indent_level() {
    // Opt-in DefaultIndent: the first argument still stays on the command
    // line, but the body indents by one indentation level as in the
    // vertical layout, so a long command name no longer pushes it
    // rightwards.
    let src =
        "target_compile_definitions(mylib INTERFACE USING_DLL COMMON_USING_DLL EXTRA_DEFINE)\n";
    let config = Config {
        line_width: 50,
        wrap_after_first_arg: true,
        wrap_after_first_arg_align: WrapAfterFirstArgAlign::DefaultIndent,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r"
    target_compile_definitions(mylib
      INTERFACE
        USING_DLL COMMON_USING_DLL EXTRA_DEFINE)
    ");
}

#[test]
fn wrap_after_first_arg_align_default_indent_in_nested_block() {
    // Inside a block the default indentation is relative to the command,
    // not to the start of the line: the body is one level deeper than
    // the command itself.
    let src = "if(FOO)\n  target_compile_definitions(mylib INTERFACE USING_DLL COMMON_USING_DLL EXTRA_DEFINE)\nendif()\n";
    let config = Config {
        line_width: 50,
        wrap_after_first_arg: true,
        wrap_after_first_arg_align: WrapAfterFirstArgAlign::DefaultIndent,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r"
    if(FOO)
      target_compile_definitions(mylib
        INTERFACE
          USING_DLL COMMON_USING_DLL EXTRA_DEFINE)
    endif()
    ");
}

#[test]
fn wrap_after_first_arg_align_default_indent_follows_tab_size() {
    // The default indentation is one configured indentation level, not a
    // fixed number of spaces.
    let src =
        "target_compile_definitions(mylib INTERFACE USING_DLL COMMON_USING_DLL EXTRA_DEFINE)\n";
    let config = Config {
        line_width: 50,
        tab_size: 4,
        wrap_after_first_arg: true,
        wrap_after_first_arg_align: WrapAfterFirstArgAlign::DefaultIndent,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r"
    target_compile_definitions(mylib
        INTERFACE
            USING_DLL COMMON_USING_DLL EXTRA_DEFINE)
    ");
}

#[test]
fn wrap_after_first_arg_align_is_inert_without_wrap_after_first_arg() {
    // The alignment only selects where a wrap_after_first_arg
    // continuation starts. With the layout itself off, both modes must
    // produce the ordinary vertical output.
    let src =
        "target_compile_definitions(mylib INTERFACE USING_DLL COMMON_USING_DLL EXTRA_DEFINE)\n";
    for align in [
        WrapAfterFirstArgAlign::DefaultIndent,
        WrapAfterFirstArgAlign::UnderFirstArg,
    ] {
        let config = Config {
            line_width: 50,
            wrap_after_first_arg_align: align,
            ..Config::default()
        };
        let formatted = format_source(src, &config).unwrap();
        assert_eq!(
            formatted,
            "target_compile_definitions(\n  mylib\n  INTERFACE\n    USING_DLL COMMON_USING_DLL EXTRA_DEFINE)\n",
            "unexpected output for {align:?}:\n{formatted}"
        );
    }
}

#[test]
fn wrap_after_first_arg_align_per_command_override_wins() {
    // A per-command override must beat the global default, so a project
    // can opt in everywhere and pin one command back.
    let src =
        "target_compile_definitions(mylib INTERFACE USING_DLL COMMON_USING_DLL EXTRA_DEFINE)\n";
    let mut per_command_overrides = HashMap::new();
    per_command_overrides.insert(
        "target_compile_definitions".to_string(),
        PerCommandConfig {
            wrap_after_first_arg_align: Some(WrapAfterFirstArgAlign::UnderFirstArg),
            ..Default::default()
        },
    );
    let config = Config {
        line_width: 50,
        wrap_after_first_arg: true,
        wrap_after_first_arg_align: WrapAfterFirstArgAlign::DefaultIndent,
        per_command_overrides,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r"
    target_compile_definitions(mylib
                               INTERFACE
                                 USING_DLL
                                 COMMON_USING_DLL
                                 EXTRA_DEFINE)
    ");
}

#[test]
fn autosort_respects_private_link_order_override() {
    let mut registry = CommandRegistry::load().unwrap();
    registry
        .merge_yaml_overrides(
            "commands:\n  target_link_libraries:\n    kwargs:\n      PRIVATE:\n        no_autosort: true\n",
        )
        .unwrap();
    let config = Config {
        enable_sort: true,
        autosort: true,
        ..Config::default()
    };
    let input = "target_link_libraries(app PRIVATE zebra apple)\n";
    let output = format_source_with_registry(input, &config, &registry).unwrap();
    insta::assert_snapshot!(output, @"target_link_libraries(app PRIVATE zebra apple)");
}

#[test]
fn autosort_does_not_scramble_structural_kwarg_sections() {
    // Autosort must never flat-sort tokens inside a kwarg section
    // whose spec declares required header positionals, nested
    // subkwargs, or nested flags. Sorting them would detach
    // positionals like FILE_SET's set name from the header or
    // separate subkwargs from their values.
    let src = "install(TARGETS foo FILE_SET HEADERS DESTINATION include COMPONENT Development)\n";
    let config = Config {
        enable_sort: true,
        autosort: true,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(
        formatted,
        @"install(TARGETS foo FILE_SET HEADERS DESTINATION include COMPONENT Development)"
    );
}

#[test]
fn autosort_does_not_reorder_property_label_sections() {
    // `set_property(... PROPERTY <name> <values…>)` has positional
    // semantics: the first token after PROPERTY is the property name,
    // the rest are its values. Autosort must not flat-sort across
    // that boundary — doing so would silently change the command's
    // meaning by promoting a value into the property-name slot.
    let src = "set_property(TARGET wrapdemo PROPERTY INTERFACE_COMPILE_FEATURES cxx_std_20 cxx_constexpr cxx_lambdas cxx_variadic_templates)\n";
    let config = Config {
        enable_sort: true,
        autosort: true,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    assert!(
        formatted.contains("PROPERTY\n    INTERFACE_COMPILE_FEATURES")
            || formatted.contains("PROPERTY INTERFACE_COMPILE_FEATURES"),
        "INTERFACE_COMPILE_FEATURES must remain the first token after PROPERTY; got:\n{formatted}"
    );
}

#[test]
fn autosort_does_not_reorder_set_target_properties_pairs() {
    // `set_target_properties(... PROPERTIES <k1> <v1> <k2> <v2> …)`
    // has pair semantics. Flat sorting would scramble keys and values
    // across pair boundaries.
    let src = "set_target_properties(mylib PROPERTIES CXX_STANDARD 20 VERSION 1.2.3 SOVERSION 1)\n";
    let config = Config {
        enable_sort: true,
        autosort: true,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    assert!(
        formatted.contains("CXX_STANDARD 20")
            && formatted.contains("VERSION 1.2.3")
            && formatted.contains("SOVERSION 1"),
        "PROPERTIES key/value pairs must stay paired; got:\n{formatted}"
    );
}

#[test]
fn autosort_still_sorts_flat_positional_sections() {
    // Regression: autosort must keep sorting legitimate flat
    // positional sections (e.g. target_link_libraries PUBLIC list)
    // whose spec has no header positionals, no nested kwargs, and no
    // nested flags.
    let src = "target_link_libraries(mylib PUBLIC zlib boost fmt)\n";
    let config = Config {
        enable_sort: true,
        autosort: true,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(
        formatted,
        @"target_link_libraries(mylib PUBLIC boost fmt zlib)"
    );
}

#[test]
fn install_targets_long_trailing_comment_on_kwarg_breaks_and_reflows() {
    // A trailing comment attached to a header kwarg that would push
    // the line past the configured line_width must not be emitted
    // inline. It breaks to its own line at the nested indent and is
    // reflowed through the shared comment formatter.
    let src = "install(TARGETS foo FILE_SET HEADERS # this is a much longer file set comment with many blahhhh blahhh blahhh blahhh blahhh blahhh blahhh blahhh blahhh blahhh blahhh blahhh\n  COMPONENT Development)\n";
    let formatted = format_source(src, &Config::default()).unwrap();

    insta::assert_snapshot!(formatted, @r"
    install(
      TARGETS foo
      FILE_SET HEADERS
        # this is a much longer file set comment with many blahhhh blahhh blahhh
        # blahhh blahhh blahhh blahhh blahhh blahhh blahhh blahhh blahhh
        COMPONENT Development)
    ");
}

#[test]
fn install_targets_prefix_comment_does_not_swallow_required_positional() {
    // A `#` line comment appearing *before* a header kwarg's required
    // positional must not land on the same output line before the
    // positional — CMake would read the positional as part of the
    // comment. FILE_SET's set name `HEADERS` is the canonical case.
    let src = "install(TARGETS foo FILE_SET # file set comment\n  HEADERS COMPONENT Development)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    assert_eq!(
        format_source(&formatted, &Config::default()).unwrap(),
        formatted
    );
    assert!(cmakefmt::semantic::semantic_equivalent(src, &formatted));

    insta::assert_snapshot!(formatted, @r"
    install(
      TARGETS foo
      FILE_SET # file set comment
        HEADERS
        COMPONENT Development)
    ");
}

#[test]
fn install_targets_trailing_comment_on_artifact_kind_stays_on_header_line() {
    // Inline comments that appear immediately after an artifact-kind
    // kwarg (e.g. `RUNTIME # Following options apply to runtime`)
    // stay on the header line when the section wraps, rather than
    // floating to their own line above the grouped subkwargs.
    let src = concat!(
        "install(TARGETS myExe mySharedLib myStaticLib ",
        "RUNTIME # Following options apply to runtime artifacts.\n",
        "COMPONENT Runtime ",
        "LIBRARY # Following options apply to library artifacts.\n",
        "COMPONENT Runtime NAMELINK_COMPONENT Development ",
        "ARCHIVE # Following options apply to archive artifacts.\n",
        "COMPONENT Development DESTINATION lib/static ",
        "FILE_SET HEADERS # Following options apply to file set HEADERS.\n",
        "COMPONENT Development)\n",
    );
    let formatted = format_source(src, &Config::default()).unwrap();

    insta::assert_snapshot!(formatted, @r"
    install(
      TARGETS myExe mySharedLib myStaticLib
      RUNTIME # Following options apply to runtime artifacts.
        COMPONENT Runtime
      LIBRARY # Following options apply to library artifacts.
        COMPONENT Runtime
        NAMELINK_COMPONENT Development
      ARCHIVE # Following options apply to archive artifacts.
        COMPONENT Development
        DESTINATION lib/static
      FILE_SET HEADERS # Following options apply to file set HEADERS.
        COMPONENT Development)
    ");
}

#[test]
fn non_nested_keyword_section_still_packs_flatly() {
    // target_link_libraries PUBLIC/PRIVATE/INTERFACE have no nested
    // kwargs declared — the pair-aware writer must not kick in here,
    // so existing flat packing behavior is preserved.
    let src =
        "target_link_libraries(mylib PUBLIC dep1 dep2 dep3 dep4 dep5 dep6 dep7 dep8 dep9 dep10)\n";
    let config = Config {
        line_width: 40,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r"
    target_link_libraries(
      mylib
      PUBLIC
        dep1
        dep2
        dep3
        dep4
        dep5
        dep6
        dep7
        dep8
        dep9
        dep10)
    ");
}

#[test]
fn control_blocks_are_indented() {
    let src = "if(FOO)\nmessage(STATUS \"a\")\nif(BAR)\nmessage(STATUS \"b\")\nelse()\nmessage(STATUS \"c\")\nendif()\nendif()\n";
    let formatted = format_source(src, &Config::default()).unwrap();

    insta::assert_snapshot!(formatted, @r#"
    if(FOO)
      message(STATUS "a")
      if(BAR)
        message(STATUS "b")
      else()
        message(STATUS "c")
      endif()
    endif()
    "#);
}

#[test]
fn project_keyword_value_with_trailing_comment_stays_inline() {
    let src =
        "project(Catch2 VERSION 3.13.0 # CML version placeholder, don't delete\n  LANGUAGES CXX)\n";
    let formatted = format_source(src, &Config::default()).unwrap();

    insta::assert_snapshot!(formatted, @r#"
    project(
      Catch2
      VERSION 3.13.0 # CML version placeholder, don't delete
      LANGUAGES CXX)
    "#);
}

#[test]
fn file_strings_uses_recognized_keywords() {
    let src = "file(STRINGS \"include/CLI/Version.hpp\" VERSION_STRING REGEX ${VERSION_REGEX})\n";
    let formatted = format_source(src, &Config::default()).unwrap();

    insta::assert_snapshot!(formatted, @r#"file(STRINGS "include/CLI/Version.hpp" VERSION_STRING REGEX ${VERSION_REGEX})"#);
}

#[test]
fn cmake_dependent_option_hwraps_in_two_lines() {
    let src = "cmake_dependent_option(CLI11_SANITIZERS \"Download the sanitizers CMake config\" OFF \"NOT CMAKE_VERSION VERSION_LESS 3.15\" OFF)\n";
    let formatted = format_source(src, &Config::default()).unwrap();

    insta::assert_snapshot!(formatted, @r#"
    cmake_dependent_option(CLI11_SANITIZERS "Download the sanitizers CMake config"
                           OFF "NOT CMAKE_VERSION VERSION_LESS 3.15" OFF)
    "#);
}

#[test]
fn if_condition_breaks_before_boolean_operator() {
    let src = "if(CMAKE_PROJECT_NAME STREQUAL PROJECT_NAME AND EXISTS \"${CMAKE_CURRENT_SOURCE_DIR}/book\")\n  add_subdirectory(book)\nendif()\n";
    let formatted = format_source(src, &Config::default()).unwrap();

    insta::assert_snapshot!(formatted, @r#"
    if(CMAKE_PROJECT_NAME STREQUAL PROJECT_NAME
       AND EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/book")
      add_subdirectory(book)
    endif()
    "#);
}

#[test]
fn anonymous_sections_go_vertical_after_max_pargs_hwrap() {
    let src = "my_custom_command(one two three four five six seven)\n";
    let config = Config {
        line_width: 30,
        max_pargs_hwrap: 6,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();

    insta::assert_snapshot!(formatted, @r#"
    my_custom_command(
      one
      two
      three
      four
      five
      six
      seven)
    "#);
}

/// Spec for a command whose keyword section has nested single-value
/// keywords, the shape `set_target_properties(... PROPERTIES ...)` has.
fn nested_single_value_kwargs_registry() -> CommandRegistry {
    let mut registry = CommandRegistry::load().unwrap();
    registry
        .merge_override_str(
            r#"
[commands.my_command]
pargs = 1

[commands.my_command.kwargs.GROUP]
nargs = "*"

[commands.my_command.kwargs.GROUP.kwargs]
SOME_KEYWORD = { nargs = 1 }
OTHER = { nargs = 1 }
"#,
            PathBuf::from("nested-single-value-kwargs.toml"),
        )
        .unwrap();
    registry
}

#[test]
fn nested_keyword_value_too_wide_indents_below_its_keyword() {
    let src = "my_command(target GROUP SOME_KEYWORD \"a-very-long-single-token-value-that-will-not-fit-on-the-keyword-line\" OTHER short)\n";
    let config = Config {
        max_pargs_hwrap: 0,
        wrap_after_first_arg: true,
        wrap_after_first_arg_align: WrapAfterFirstArgAlign::DefaultIndent,
        dangle_parens: true,
        ..Config::default()
    };
    let registry = nested_single_value_kwargs_registry();
    let formatted = format_source_with_registry(src, &config, &registry).unwrap();

    insta::assert_snapshot!(formatted, @r#"
    my_command(target
      GROUP
        SOME_KEYWORD
          "a-very-long-single-token-value-that-will-not-fit-on-the-keyword-line"
        OTHER short
    )
    "#);
    assert!(cmakefmt::semantic::semantic_equivalent(src, &formatted));
    assert_eq!(
        format_source_with_registry(&formatted, &config, &registry).unwrap(),
        formatted
    );
}

#[test]
fn nested_keyword_value_that_fits_stays_on_the_keyword_line() {
    let src =
        "my_command(target GROUP SOME_KEYWORD \"${some_prefix}${name}\" OTHER \"${another_prefix}${name}\")\n";
    let config = Config {
        max_pargs_hwrap: 0,
        wrap_after_first_arg: true,
        wrap_after_first_arg_align: WrapAfterFirstArgAlign::DefaultIndent,
        dangle_parens: true,
        ..Config::default()
    };
    let registry = nested_single_value_kwargs_registry();
    let formatted = format_source_with_registry(src, &config, &registry).unwrap();

    insta::assert_snapshot!(formatted, @r#"
    my_command(target
      GROUP
        SOME_KEYWORD "${some_prefix}${name}"
        OTHER "${another_prefix}${name}"
    )
    "#);
    assert!(cmakefmt::semantic::semantic_equivalent(src, &formatted));
    assert_eq!(
        format_source_with_registry(&formatted, &config, &registry).unwrap(),
        formatted
    );
}

/// Format `install(... COMPONENT <value> ...)`, with a value of
/// `value_width` characters, at a width at which the value cannot share
/// its keyword's line, and check that the result fits, is idempotent and
/// is semantically equivalent to the input.
fn format_too_wide_component(value_width: usize, continuation_align: ContinuationAlign) -> String {
    let source = format!(
        "install(TARGETS lib RUNTIME COMPONENT {} DESTINATION lib)\n",
        "a".repeat(value_width)
    );
    let config = Config {
        line_width: 40,
        continuation_align,
        require_valid_layout: true,
        ..Config::default()
    };
    let formatted = format_source(&source, &config).unwrap();
    assert!(formatted
        .lines()
        .all(|line| line.chars().count() <= config.line_width));
    assert!(cmakefmt::semantic::semantic_equivalent(&source, &formatted));
    assert_eq!(format_source(&formatted, &config).unwrap(), formatted);
    formatted
}

#[test]
fn nested_keyword_value_too_wide_keeps_same_indent() {
    // The value fits at the keyword's own indent, but would not fit one
    // level below it, so SameIndent must not add that extra level.
    insta::assert_snapshot!(format_too_wide_component(36, ContinuationAlign::SameIndent), @r"
    install(
      TARGETS lib
      RUNTIME
        COMPONENT
        aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
        DESTINATION lib)
    ");
}

#[test]
fn nested_keyword_value_too_wide_indents_under_first_value() {
    // The value fits one level below its keyword, but not under the
    // column of the first value beside it.
    insta::assert_snapshot!(format_too_wide_component(34, ContinuationAlign::UnderFirstValue), @r"
    install(
      TARGETS lib
      RUNTIME
        COMPONENT
          aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
        DESTINATION lib)
    ");
}

#[test]
fn custom_function_spec_sections_are_honored() {
    let src = "my_custom_command(mylib ARG_TYPES networkaccess networkinformation tls SOURCES a.cpp a.h b.cpp b.h c.cpp c.h d.cpp LIBRARIES spdlog::spdlog HIDDEN_LIBRARIES special_hidden_library)\n";
    let file = parser::parse(src).unwrap();
    let config = Config {
        max_pargs_hwrap: 2,
        ..Config::default()
    };
    let mut registry = CommandRegistry::load().unwrap();
    let overrides = r#"
[commands.my_custom_command]
pargs = 1

[commands.my_custom_command.kwargs.ARG_TYPES]
nargs = "+"

[commands.my_custom_command.kwargs.SOURCES]
nargs = "+"

[commands.my_custom_command.kwargs.LIBRARIES]
nargs = "+"

[commands.my_custom_command.kwargs.HIDDEN_LIBRARIES]
nargs = "+"
"#;
    registry
        .merge_override_str(overrides, PathBuf::from("test-custom-spec.toml"))
        .unwrap();

    let formatted = formatter::format_parsed_file(src, &file, &config, &registry).unwrap();

    insta::assert_snapshot!(formatted, @r#"
    my_custom_command(
      mylib
      ARG_TYPES
        networkaccess
        networkinformation
        tls
      SOURCES
        a.cpp
        a.h
        b.cpp
        b.h
        c.cpp
        c.h
        d.cpp
      LIBRARIES spdlog::spdlog
      HIDDEN_LIBRARIES special_hidden_library)
    "#);
}

// --- Config tests ---

#[test]
fn command_case_upper() {
    let src = "cmake_minimum_required(VERSION 3.20)\n";
    let config = Config {
        command_case: CaseStyle::Upper,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @"CMAKE_MINIMUM_REQUIRED(VERSION 3.20)");
}

#[test]
fn command_case_unchanged() {
    let src = "CMAKE_MINIMUM_REQUIRED(VERSION 3.20)\n";
    let config = Config {
        command_case: CaseStyle::Unchanged,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @"CMAKE_MINIMUM_REQUIRED(VERSION 3.20)");
}

#[test]
fn keyword_case_lower() {
    let src = "target_link_libraries(foo PUBLIC bar)\n";
    let config = Config {
        keyword_case: CaseStyle::Lower,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @"target_link_libraries(foo public bar)");
}

#[test]
fn keyword_case_unchanged() {
    let src = "target_link_libraries(foo Public bar)\n";
    let config = Config {
        keyword_case: CaseStyle::Unchanged,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @"target_link_libraries(foo Public bar)");
}

#[test]
fn dangle_parens_true() {
    let src = "target_link_libraries(mylib PUBLIC foo bar baz qux quux corge grault garply)\n";
    let config = Config {
        line_width: 40,
        dangle_parens: true,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @"
    target_link_libraries(
      mylib
      PUBLIC
        foo
        bar
        baz
        qux
        quux
        corge
        grault
        garply
    )
    ");
}

#[test]
fn dangle_parens_does_not_wrap_inline_set() {
    let src = "set(IS_TOP_LEVEL TRUE)\n";
    let config = Config {
        dangle_parens: true,
        max_pargs_hwrap: 1,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @"set(IS_TOP_LEVEL TRUE)");
}

#[test]
fn argument_comment_style_preserve_retains_both_placements() {
    let source = "custom_command(\n first # explains first\n # explains second\n second\n)\n";
    let config = Config {
        dangle_parens: true,
        ..Config::default()
    };
    let formatted = format_source(source, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    custom_command(
      first # explains first
      # explains second
      second
    )
    ");
    assert_eq!(formatted, format_source(&formatted, &config).unwrap());
}

#[test]
fn argument_comment_style_standalone_detaches_inline_comments() {
    let source = "custom_command(\n first # explains first\n # explains second\n second\n)\n";
    let config = Config {
        argument_comment_style: cmakefmt::ArgumentCommentStyle::Standalone,
        dangle_parens: true,
        ..Config::default()
    };
    let formatted = format_source(source, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    custom_command(
      first
      # explains first
      # explains second
      second
    )
    ");
    assert_eq!(formatted, format_source(&formatted, &config).unwrap());
}

#[test]
fn argument_comment_style_preserve_never_attaches_standalone_comments() {
    let config = Config::default();
    let source = "custom_command(\n first\n # explains second\n second)\n";
    let formatted = format_source(source, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    custom_command(
      first
      # explains second
      second)
    ");
}

#[test]
fn argument_comment_style_preserve_wraps_long_inline_comments() {
    let config = Config {
        line_width: 25,
        ..Config::default()
    };
    let source = "custom_command(first # a long inline comment that does not fit\n second)\n";
    let formatted = format_source(source, &config).unwrap();
    assert!(!formatted.lines().any(|line| line.contains("first #")));
    assert!(formatted
        .lines()
        .all(|line| line.chars().count() <= config.line_width));
    assert_eq!(formatted, format_source(&formatted, &config).unwrap());
    assert!(cmakefmt::semantic::semantic_equivalent(source, &formatted));
}

#[test]
fn argument_comment_style_keeps_comment_blocks_standalone() {
    let src = r#"FetchContent_Declare(
  example
  # TODO: switch to an official tag
  # after upstream fixes land
  GIT_REPOSITORY https://github.com/example/example.git
)
"#;
    let config = Config {
        argument_comment_style: cmakefmt::ArgumentCommentStyle::Standalone,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    fetchcontent_declare(
      example
      # TODO: switch to an official tag
      # after upstream fixes land
      GIT_REPOSITORY https://github.com/example/example.git)
    "#);
}

#[test]
fn argument_comment_style_across_layouts_is_idempotent() {
    for source in [
        "custom_command(\n  # leading comment\n  first\n  # middle comment\n  second\n)\n",
        "custom_command(first # note\n second third fourth)\n",
        "target_sources(example PRIVATE\n # source explanation\n first.cpp second.cpp third.cpp)\n",
        "set(SOURCES\n # source explanation\n first.cpp second.cpp third.cpp)\n",
    ] {
        for wrap_after_first_arg in [false, true] {
            for max_pargs_hwrap in [0, 6] {
                for line_width in [35, 120] {
                    let config = Config {
                        argument_comment_style: cmakefmt::ArgumentCommentStyle::Standalone,
                        wrap_after_first_arg,
                        max_pargs_hwrap,
                        line_width,
                        ..Config::default()
                    };
                    let formatted = format_source(source, &config).unwrap();
                    assert_eq!(formatted, format_source(&formatted, &config).unwrap());
                    assert!(cmakefmt::semantic::semantic_equivalent(source, &formatted));
                    let original_comments: Vec<_> = source
                        .lines()
                        .filter_map(|line| line.find('#').map(|index| line[index..].trim()))
                        .collect();
                    let formatted_comments: Vec<_> = formatted
                        .lines()
                        .filter_map(|line| {
                            let trimmed = line.trim();
                            trimmed.starts_with('#').then_some(trimmed)
                        })
                        .collect();
                    // Markup may reflow a comment at narrow widths. Its words
                    // must survive and every resulting line must stay standalone.
                    let comment_words = |comments: Vec<&str>| {
                        comments
                            .into_iter()
                            .flat_map(|comment| {
                                comment
                                    .trim_start_matches('#')
                                    .split_whitespace()
                                    .map(str::to_owned)
                            })
                            .collect::<Vec<_>>()
                    };
                    assert_eq!(
                        comment_words(original_comments),
                        comment_words(formatted_comments),
                        "{formatted}"
                    );
                }
            }
        }
    }
}

#[test]
fn dangle_parens_false() {
    let src = "target_link_libraries(mylib PUBLIC foo bar baz qux quux corge grault garply)\n";
    let config = Config {
        line_width: 40,
        dangle_parens: false,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @"
    target_link_libraries(
      mylib
      PUBLIC
        foo
        bar
        baz
        qux
        quux
        corge
        grault
        garply)
    ");
}

#[test]
fn separate_ctrl_name_with_space() {
    let src = "if(TRUE)\nendif()\n";
    let config = Config {
        separate_ctrl_name_with_space: true,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @"
    if (TRUE)
    endif ()
    ");
}

#[test]
fn separate_fn_name_with_space() {
    let src = "project(foo)\nmy_func(ARG)\n";
    let config = Config {
        separate_fn_name_with_space: true,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @"
    project (foo)
    my_func (ARG)
    ");
}

#[test]
fn tab_size_4() {
    let src = "target_link_libraries(mylib PUBLIC foo bar baz qux quux)\n";
    let config = Config {
        line_width: 40,
        tab_size: 4,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @"
    target_link_libraries(
        mylib
        PUBLIC foo bar baz qux quux)
    ");
}

#[test]
fn use_tabchars() {
    let src = "target_link_libraries(mylib PUBLIC foo bar baz qux quux corge grault)\n";
    let config = Config {
        line_width: 40,
        use_tabchars: true,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    // With tabs, indentation uses \t instead of spaces
    assert!(formatted.contains("\t"));
    assert!(formatted.contains("\tmylib"));
}

#[test]
fn use_tabchars_preserves_multiline_literal_content() {
    // The interior lines of a multi-line bracket argument are literal string
    // content. Their leading whitespace is part of the value and must NOT be
    // converted to tabs when `use_tabchars` is enabled — doing so would change
    // the semantics of the CMake source.
    let src = "foo([[\n    indented content line\n]])\n";
    let config = Config {
        use_tabchars: true,
        tab_size: 2,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    // The literal content line keeps its four leading spaces verbatim.
    assert!(
        formatted.contains("    indented content line"),
        "literal bracket content must be preserved verbatim, got:\n{formatted}"
    );
    // It must not have been rewritten into tab indentation.
    assert!(
        !formatted.contains("\t\tindented content line"),
        "literal bracket content must not be tab-converted, got:\n{formatted}"
    );
}

#[test]
fn use_tabchars_preserves_multiline_quoted_content() {
    // Same guarantee for a multi-line quoted-string argument: leading spaces on
    // continuation lines are part of the string value.
    let src = "foo(\"line one\n    line two with leading spaces\")\n";
    let config = Config {
        use_tabchars: true,
        tab_size: 2,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    assert!(
        formatted.contains("    line two with leading spaces"),
        "literal quoted content must be preserved verbatim, got:\n{formatted}"
    );
}

#[test]
fn max_empty_lines_zero() {
    let src = "message(a)\n\n\n\nmessage(b)\n";
    let config = Config {
        max_empty_lines: 0,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @"
    message(a)
    message(b)
    ");
}

#[test]
fn max_empty_lines_two() {
    let src = "message(a)\n\n\n\n\nmessage(b)\n";
    let config = Config {
        max_empty_lines: 2,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @"
    message(a)


    message(b)
    ");
}

#[test]
fn per_command_override() {
    let src = "SET(VAR value)\nmessage(STATUS \"hello\")\n";
    let mut per_command_overrides = HashMap::new();
    per_command_overrides.insert(
        "set".to_string(),
        PerCommandConfig {
            command_case: Some(CaseStyle::Upper),
            ..Default::default()
        },
    );
    let config = Config {
        command_case: CaseStyle::Lower,
        per_command_overrides,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    SET(VAR value)
    message(STATUS "hello")
    "#);
}

#[test]
fn dangle_align_open() {
    let src = "target_link_libraries(mylib PUBLIC foo bar baz qux quux corge grault garply)\n";
    let config = Config {
        line_width: 40,
        dangle_parens: true,
        dangle_align: DangleAlign::Open,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    // The closing paren should be aligned with the opening paren column (21)
    let lines: Vec<&str> = formatted.lines().collect();
    let last = lines.last().unwrap();
    assert_eq!(last, &format!("{})", " ".repeat(21)));
}

// --- Phase-16 config option tests ---

#[test]
fn disable_returns_source_unchanged() {
    let src = "message(  hello   world  )\n";
    let config = Config {
        disable: true,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    assert_eq!(formatted, src);
}

#[test]
fn line_ending_windows_produces_crlf() {
    use cmakefmt::LineEnding;
    let src = "message(hello)\n";
    let config = Config {
        line_ending: LineEnding::Windows,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    assert!(formatted.contains("\r\n"), "expected CRLF line ending");
    assert!(!formatted.replace("\r\n", "").contains('\r'), "no stray CR");
}

#[test]
fn line_ending_auto_detects_crlf_from_input() {
    use cmakefmt::LineEnding;
    let src = "message(hello)\r\nset(X 1)\r\n";
    let config = Config {
        line_ending: LineEnding::Auto,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    assert!(
        formatted.contains("\r\n"),
        "auto should preserve CRLF from input"
    );
}

#[test]
fn line_ending_auto_detects_lf_from_input() {
    use cmakefmt::LineEnding;
    let src = "message(hello)\nset(X 1)\n";
    let config = Config {
        line_ending: LineEnding::Auto,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    assert!(
        !formatted.contains("\r\n"),
        "auto should preserve LF from input"
    );
}

#[test]
fn always_wrap_forces_vertical_layout() {
    // Without always_wrap this fits on one line; with it it must be vertical.
    let src = "message(hello world)\n";
    let config = Config {
        always_wrap: vec!["message".to_string()],
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    assert!(
        formatted.lines().count() > 1,
        "always_wrap should force multiline output"
    );
}

#[test]
fn require_valid_layout_errors_on_overlong_line() {
    use cmakefmt::Error;
    let src =
        "message(\"this is a very very very very very very long argument that exceeds limit\")\n";
    let config = Config {
        line_width: 40,
        require_valid_layout: true,
        ..Config::default()
    };
    let result = format_source(src, &config);
    assert!(
        matches!(result, Err(Error::LayoutTooWide { .. })),
        "expected LayoutTooWide error, got: {result:?}"
    );
}

#[test]
fn require_valid_layout_passes_when_lines_fit() {
    let src = "message(hello)\n";
    let config = Config {
        line_width: 40,
        require_valid_layout: true,
        ..Config::default()
    };
    assert!(format_source(src, &config).is_ok());
}

#[test]
fn fractional_tab_policy_use_space_preserves_remainder() {
    use cmakefmt::FractionalTabPolicy;
    // "set(" is 4 chars wide; with tab_size=3 the hanging-wrap continuation
    // is 4 spaces = 1 full tab + 1 fractional space.
    // UseSpace keeps the fractional space, so continuation lines start with "\t ".
    let src = "set(AVAR BVAR CVAR DVAR)\n";
    let config = Config {
        use_tabchars: true,
        tab_size: 3,
        line_width: 15, // forces multi-line hanging wrap
        fractional_tab_policy: FractionalTabPolicy::UseSpace,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    let has_tab_space = formatted.lines().any(|l| l.starts_with("\t "));
    assert!(
        has_tab_space,
        "use-space should produce tab+space for fractional indentation, got:\n{formatted}"
    );
}

#[test]
fn fractional_tab_policy_round_up_promotes_to_tab() {
    use cmakefmt::FractionalTabPolicy;
    // Same setup: "set(" = 4 chars, tab_size=3 → 1 full tab + 1 fractional.
    // RoundUp promotes the fractional space to an extra tab, so continuation
    // lines start with "\t\t" rather than "\t ".
    let src = "set(AVAR BVAR CVAR DVAR)\n";
    let config = Config {
        use_tabchars: true,
        tab_size: 3,
        line_width: 15,
        fractional_tab_policy: FractionalTabPolicy::RoundUp,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    let has_double_tab = formatted.lines().any(|l| l.starts_with("\t\t"));
    assert!(
        has_double_tab,
        "round-up should promote fractional space to extra tab, got:\n{formatted}"
    );
}

// --- Phase 47g Tier 1 builtins (Pass 1 of CMake spec coverage) ---

#[test]
fn mark_as_advanced_force_flag_separates_when_wrapping() {
    // line_width forces a wrap; FORCE recognised as a flag should land on
    // its own line above the variable list, not be packed inline as a
    // positional. Prior to Phase 47g (pargs: "*") FORCE had no special
    // status and would pack with the variables.
    let src = "mark_as_advanced(FORCE LONG_VAR_ONE LONG_VAR_TWO LONG_VAR_THREE LONG_VAR_FOUR)\n";
    let config = Config {
        line_width: 40,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    mark_as_advanced(
      FORCE
        LONG_VAR_ONE LONG_VAR_TWO
        LONG_VAR_THREE LONG_VAR_FOUR)
    ");
}

#[test]
fn include_directories_flags_recognized_when_wrapping() {
    // BEFORE and SYSTEM are flags; once wrapped they should be visibly
    // separate from the directory positional list.
    let src = "include_directories(BEFORE SYSTEM /usr/local/include/path1 /opt/include/path2 /opt/include/path3)\n";
    let config = Config {
        line_width: 40,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    include_directories(
      BEFORE
      SYSTEM
        /usr/local/include/path1
        /opt/include/path2
        /opt/include/path3)
    ");
}

#[test]
fn link_directories_after_flag_separates_when_wrapping() {
    let src =
        "link_directories(AFTER /usr/lib/path1 /usr/lib/path2 /opt/lib/path3 /opt/lib/path4)\n";
    let config = Config {
        line_width: 40,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    link_directories(
      AFTER
        /usr/lib/path1 /usr/lib/path2
        /opt/lib/path3 /opt/lib/path4)
    ");
}

// --- Phase 47g Tier 2/3 builtins (Pass 1 of CMake spec coverage) ---

#[test]
fn target_compile_features_visibility_kwargs_separate_when_wrapping() {
    // PUBLIC and PRIVATE recognised as visibility kwargs; once wrapped they
    // become separate keyword sections each with their feature list. With
    // the prior pargs: "*" stub, all tokens packed flat.
    let src = "target_compile_features(mylib PUBLIC cxx_std_17 cxx_constexpr cxx_lambdas PRIVATE cxx_inline_namespaces)\n";
    let config = Config {
        line_width: 50,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    target_compile_features(
      mylib
      PUBLIC cxx_std_17 cxx_constexpr cxx_lambdas
      PRIVATE cxx_inline_namespaces)
    ");
}

#[test]
fn property_pairs_wrap_together_issue_266() {
    let source = r#"set_target_properties(curl PROPERTIES
    IMPORTED_LOCATION "${CURL_INSTALL_DIR}/build/lib/libcurl.so"
    INTERFACE_INCLUDE_DIRECTORIES "${CURL_INCLUDE_DIR}"
)
"#;
    let config = Config {
        line_width: 100,
        tab_size: 4,
        command_case: CaseStyle::Unchanged,
        ..Config::default()
    };
    let output = format_source(source, &config).unwrap();
    insta::assert_snapshot!(output);
    assert!(cmakefmt::semantic::semantic_equivalent(source, &output));
    assert_eq!(format_source(&output, &config).unwrap(), output);
}

#[test]
fn custom_pairwise_sections_preserve_pair_order() {
    for source in [
        "commands:\n  custom:\n    kwargs:\n      PAIRS:\n        pairwise: true\n        sortable: true\n",
        "[commands.custom.kwargs.PAIRS]\npairwise = true\nsortable = true\n",
    ] {
        let mut registry = CommandRegistry::load().unwrap();
        if source.starts_with('[') {
            registry.merge_toml_overrides(source).unwrap();
        } else {
            registry.merge_yaml_overrides(source).unwrap();
        }
        let config = Config {
            always_wrap: vec!["custom".to_owned()],
            enable_sort: true,
            autosort: true,
            ..Config::default()
        };
        let input = "custom(PAIRS Z last A first)\n";
        let output = format_source_with_registry(input, &config, &registry).unwrap();
        insta::allow_duplicates! {
            insta::assert_snapshot!(output, @r#"
            custom(
              PAIRS
                Z last
                A first)
            "#);
        }
        assert!(cmakefmt::semantic::semantic_equivalent(input, &output));
        assert_eq!(format_source_with_registry(&output, &config, &registry).unwrap(), output);
    }
}

#[test]
fn property_pairs_keep_comments_and_literals() {
    let source = r#"set_target_properties(lib PROPERTIES
    A one # first pair
    # next pair
    B # between key and value
    "two words"
    C "a;b"
    D "$<IF:$<BOOL:${flag}>,yes,no>"
    E [=[first
second]=]
    F ""
    G "a long value that cannot fit beside its property name at this width"
    ODD
)
"#;
    let config = Config {
        line_width: 48,
        ..Config::default()
    };
    let output = format_source(source, &config).unwrap();
    insta::assert_snapshot!(output);
    assert!(cmakefmt::semantic::semantic_equivalent(source, &output));
    assert_eq!(format_source(&output, &config).unwrap(), output);
}

#[test]
fn property_pair_value_too_wide_indents_below_its_name() {
    let source = "set_target_properties(mylib PROPERTIES INTERFACE_LINK_LIBRARIES \"a-very-long-value-that-will-not-fit-beside-its-property-name\" FOLDER libs)\n";
    let config = Config::default();
    let output = format_source(source, &config).unwrap();
    insta::assert_snapshot!(output);
    assert!(cmakefmt::semantic::semantic_equivalent(source, &output));
    assert_eq!(format_source(&output, &config).unwrap(), output);
}

#[test]
fn property_pair_value_too_wide_keeps_its_trailing_comment() {
    // The first comment fits beside the indented value, the second one has
    // to go to its own line, and the value must be indented in both cases,
    // and in the same way on the second run, after the second comment has
    // become a standalone one.
    let source = r#"set_target_properties(lib PROPERTIES LONG_PROPERTY_NAME "123456789012345678901234567" # x
FOLDER libs)
set_target_properties(lib PROPERTIES LONG_PROPERTY_NAME "123456789012345678901234567890" # xx
FOLDER libs)
"#;
    let config = Config {
        line_width: 40,
        ..Config::default()
    };
    let output = format_source(source, &config).unwrap();
    insta::assert_snapshot!(output);
    assert!(cmakefmt::semantic::semantic_equivalent(source, &output));
    assert_eq!(format_source(&output, &config).unwrap(), output);
}

#[test]
fn property_pairs_apply_to_related_commands_and_layouts() {
    for (name, leading) in [
        ("set_target_properties", "lib"),
        ("set_directory_properties", ""),
        ("set_source_files_properties", "file.cpp DIRECTORY src"),
        ("set_tests_properties", "test DIRECTORY tests"),
        ("set_package_properties", "Package"),
    ] {
        let source = format!("{name}({leading} PROPERTIES Z last A first)\n");
        let inline = format_source(&source, &Config::default()).unwrap();
        assert_eq!(inline.lines().count(), 1, "{inline}");
        for max_pargs_hwrap in [0, 20] {
            for wrap_after_first_arg in [false, true] {
                let config = Config {
                    always_wrap: vec![name.to_owned()],
                    max_pargs_hwrap,
                    max_subgroups_hwrap: 20,
                    wrap_after_first_arg,
                    enable_sort: true,
                    autosort: true,
                    ..Config::default()
                };
                let output = format_source(&source, &config).unwrap();
                assert!(
                    output.lines().any(|line| line.trim() == "Z last"),
                    "{output}"
                );
                assert!(
                    output.lines().any(|line| line.trim() == "A first)"),
                    "{output}"
                );
                assert!(cmakefmt::semantic::semantic_equivalent(&source, &output));
                assert_eq!(format_source(&output, &config).unwrap(), output);
            }
        }
    }
}

#[test]
fn property_pairs_treat_keyword_spellings_as_data() {
    let source = "set_source_files_properties(file.cpp DIRECTORY src PROPERTIES CUSTOM DIRECTORY PROPERTIES TARGET_DIRECTORY DIRECTORY properties)\n";
    let config = Config {
        always_wrap: vec!["set_source_files_properties".to_owned()],
        keyword_case: CaseStyle::Lower,
        ..Config::default()
    };
    let output = format_source(source, &config).unwrap();
    insta::assert_snapshot!(output);
    assert!(output.contains("CUSTOM DIRECTORY\n"), "{output}");
    assert!(output.contains("PROPERTIES TARGET_DIRECTORY\n"), "{output}");
    assert!(output.contains("DIRECTORY properties)"), "{output}");
    assert!(cmakefmt::semantic::semantic_equivalent(source, &output));
    assert_eq!(format_source(&output, &config).unwrap(), output);
}

#[test]
fn set_tests_properties_kwargs_separate_when_wrapping() {
    let src = "set_tests_properties(mytest other_test third_test DIRECTORY some_dir PROPERTIES TIMEOUT 30 LABELS \"slow\" WILL_FAIL TRUE)\n";
    let config = Config {
        line_width: 50,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    set_tests_properties(
      mytest other_test third_test
      DIRECTORY some_dir
      PROPERTIES
        TIMEOUT 30
        LABELS "slow"
        WILL_FAIL TRUE)
    "#);
}

#[test]
fn define_property_scope_flags_separate_when_wrapping() {
    let src = "define_property(TARGET PROPERTY MY_LONG_PROPERTY_NAME INHERITED BRIEF_DOCS \"Brief docs about the property\" FULL_DOCS \"Full docs go here\")\n";
    let config = Config {
        line_width: 50,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    define_property(
      TARGET
      PROPERTY MY_LONG_PROPERTY_NAME
      INHERITED
      BRIEF_DOCS "Brief docs about the property"
      FULL_DOCS "Full docs go here")
    "#);
}

#[test]
fn ctest_test_kwargs_and_flags_separate_when_wrapping() {
    let src = "ctest_test(BUILD ${CTEST_BINARY_DIRECTORY} PARALLEL_LEVEL 4 STOP_ON_FAILURE INCLUDE_LABEL \"unit\" RETURN_VALUE result_var)\n";
    let config = Config {
        line_width: 50,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    ctest_test(
      BUILD ${CTEST_BINARY_DIRECTORY}
      PARALLEL_LEVEL 4
      STOP_ON_FAILURE
      INCLUDE_LABEL "unit"
      RETURN_VALUE result_var)
    "#);
}

#[test]
fn add_test_name_form_kwargs_separate_when_wrapping() {
    let src = "add_test(NAME my_long_test_name COMMAND my_executable arg1 arg2 arg3 CONFIGURATIONS Debug Release WORKING_DIRECTORY /tmp/test)\n";
    let config = Config {
        line_width: 50,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    add_test(
      NAME my_long_test_name
      COMMAND my_executable arg1 arg2 arg3
      CONFIGURATIONS Debug Release
      WORKING_DIRECTORY /tmp/test)
    ");
}

#[test]
fn add_test_legacy_form_packs_all_args_as_positionals() {
    // Legacy form (no NAME discriminator) — fallback DEFAULT form treats
    // everything as positionals, no kwarg recognition.
    let src = "add_test(simple_test_name my_executable arg1 arg2 arg3 arg4 arg5 arg6)\n";
    let config = Config {
        line_width: 50,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    add_test(
      simple_test_name
      my_executable
      arg1
      arg2
      arg3
      arg4
      arg5
      arg6)
    ");
}

#[test]
fn source_group_tree_form_kwargs_separate_when_wrapping() {
    let src = "source_group(TREE ${CMAKE_CURRENT_SOURCE_DIR}/include PREFIX HeaderFiles FILES alpha.h beta.h gamma.h delta.h)\n";
    let config = Config {
        line_width: 50,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    source_group(
      TREE ${CMAKE_CURRENT_SOURCE_DIR}/include
      PREFIX HeaderFiles
      FILES alpha.h beta.h gamma.h delta.h)
    ");
}

#[test]
fn source_group_default_form_kwargs_separate_when_wrapping() {
    let src = "source_group(\"Source Files\" FILES main.cpp util.cpp helper.cpp REGULAR_EXPRESSION \".*\\\\.cpp$\")\n";
    let config = Config {
        line_width: 50,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    // Verifies the fallback form is correctly applied (source_group's
    // first arg "Source Files" is not the TREE discriminator, so the
    // fallback FILES/REGULAR_EXPRESSION kwargs apply). Earlier the spec
    // used a "DEFAULT" form name that wasn't recognised by form_for(),
    // which silently fell back to the first form (TREE) where
    // REGULAR_EXPRESSION was not a kwarg.
    insta::assert_snapshot!(formatted, @r#"
    source_group(
      "Source Files"
      FILES main.cpp util.cpp helper.cpp
      REGULAR_EXPRESSION ".*\\.cpp$")
    "#);
}

#[test]
fn cmake_path_get_form_recognizes_modifier_flags() {
    // GET form: pargs=2 (path-var, out-var) plus kind-keyword flag.
    // Verifies that EXTENSION + LAST_ONLY are both recognised as flags.
    let src = "cmake_path(GET FOO_PATH_VAR EXTENSION LAST_ONLY FOO_EXT_OUT_VARIABLE)\n";
    let config = Config {
        line_width: 40,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    cmake_path(
      GET FOO_PATH_VAR
      EXTENSION
      LAST_ONLY FOO_EXT_OUT_VARIABLE)
    ");
}

#[test]
fn cmake_path_absolute_path_form_kwargs_separate_when_wrapping() {
    let src = "cmake_path(ABSOLUTE_PATH RELATIVE_INPUT BASE_DIRECTORY ${CMAKE_CURRENT_SOURCE_DIR} NORMALIZE OUTPUT_VARIABLE ABS_RESULT)\n";
    let config = Config {
        line_width: 50,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    cmake_path(
      ABSOLUTE_PATH RELATIVE_INPUT
      BASE_DIRECTORY ${CMAKE_CURRENT_SOURCE_DIR}
      NORMALIZE
      OUTPUT_VARIABLE ABS_RESULT)
    ");
}

// --- Phase 54 module command coverage (Pass 1 of CMake module spec) ---

#[test]
fn fetchcontent_getproperties_kwargs_separate_when_wrapping() {
    let src = "FetchContent_GetProperties(googletest SOURCE_DIR gtest_src BINARY_DIR gtest_build POPULATED gtest_done)\n";
    let config = Config {
        line_width: 50,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    fetchcontent_getproperties(
      googletest
      SOURCE_DIR gtest_src
      BINARY_DIR gtest_build
      POPULATED gtest_done)
    ");
}

#[test]
fn pkg_get_variable_define_variables_kwarg_recognized() {
    let src = "pkg_get_variable(LIB_PREFIX libssl prefix DEFINE_VARIABLES PREFIX=/usr/local INCLUDEDIR=/usr/local/include)\n";
    let config = Config {
        line_width: 50,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    pkg_get_variable(
      LIB_PREFIX libssl prefix
      DEFINE_VARIABLES
        PREFIX=/usr/local
        INCLUDEDIR=/usr/local/include)
    ");
}

#[test]
fn externalproject_add_kwargs_separate_when_wrapping() {
    let src = "ExternalProject_Add(myExtProj GIT_REPOSITORY https://github.com/example/foo.git GIT_TAG v1.2.3 GIT_SHALLOW TRUE CMAKE_ARGS -DBUILD_SHARED_LIBS=ON BUILD_COMMAND ${CMAKE_COMMAND} --build . LOG_BUILD ON)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r"
    externalproject_add(
      myExtProj
      GIT_REPOSITORY https://github.com/example/foo.git
      GIT_TAG v1.2.3
      GIT_SHALLOW TRUE
      CMAKE_ARGS -DBUILD_SHARED_LIBS=ON
      BUILD_COMMAND ${CMAKE_COMMAND} --build .
      LOG_BUILD ON)
    ");
}

#[test]
fn fetchcontent_declare_recognizes_flags_and_kwargs() {
    let src = "FetchContent_Declare(googletest GIT_REPOSITORY https://github.com/google/googletest.git GIT_TAG v1.14.0 SYSTEM EXCLUDE_FROM_ALL FIND_PACKAGE_ARGS NAMES GTest)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r"
    fetchcontent_declare(
      googletest
      GIT_REPOSITORY https://github.com/google/googletest.git
      GIT_TAG v1.14.0
      SYSTEM
      EXCLUDE_FROM_ALL
      FIND_PACKAGE_ARGS NAMES GTest)
    ");
}

#[test]
fn check_ipo_supported_kwargs_separate_when_wrapping() {
    // Wrap pressure forces RESULT/OUTPUT/LANGUAGES kwargs onto their own
    // lines. Without the spec they would all pack into one positional list
    // — the kwarg recognition is what gives them structural separation.
    let src = "check_ipo_supported(RESULT IPO_OK OUTPUT IPO_ERROR LANGUAGES C CXX Fortran)\n";
    let config = Config {
        line_width: 40,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    check_ipo_supported(
      RESULT IPO_OK
      OUTPUT IPO_ERROR
      LANGUAGES C CXX Fortran)
    ");
}

#[test]
fn find_dependency_kwargs_separate_when_wrapping() {
    let src = "find_dependency(Boost 1.70 REQUIRED COMPONENTS filesystem system iostreams program_options OPTIONAL_COMPONENTS regex)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r"
    find_dependency(
      Boost 1.70
      REQUIRED
      COMPONENTS filesystem system iostreams program_options
      OPTIONAL_COMPONENTS regex)
    ");
}

#[test]
fn gtest_discover_tests_kwargs_separate_when_wrapping() {
    let src = "gtest_discover_tests(my_test EXTRA_ARGS --verbose --color=yes WORKING_DIRECTORY ${CMAKE_CURRENT_BINARY_DIR} TEST_PREFIX MyTest. PROPERTIES TIMEOUT 30 LABELS unit DISCOVERY_TIMEOUT 60)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r"
    gtest_discover_tests(
      my_test
      EXTRA_ARGS --verbose --color=yes
      WORKING_DIRECTORY ${CMAKE_CURRENT_BINARY_DIR}
      TEST_PREFIX MyTest.
      PROPERTIES TIMEOUT 30 LABELS unit
      DISCOVERY_TIMEOUT 60)
    ");
}

#[test]
fn externalproject_get_property_packs_property_list_under_wrap() {
    // Variadic positionals should pack horizontally up to the line
    // budget rather than going one-per-line. With seven properties and
    // a narrow line_width, the formatter still wraps them as a flat
    // packed list rather than as a kwarg-style vertical block.
    let src = "ExternalProject_Get_Property(myExtProj SOURCE_DIR BINARY_DIR INSTALL_DIR STAMP_DIR DOWNLOAD_DIR LOG_DIR TMP_DIR)\n";
    let config = Config {
        line_width: 50,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    externalproject_get_property(
      myExtProj
      SOURCE_DIR
      BINARY_DIR
      INSTALL_DIR
      STAMP_DIR
      DOWNLOAD_DIR
      LOG_DIR
      TMP_DIR)
    ");
}

#[test]
fn check_include_file_packs_when_inline() {
    // Representative of the ~25 trivial-pargs Check* commands. With
    // three positionals and a comfortable line_width, the call fits
    // on one line. The spec entry is `pargs: "2+"` which does not
    // change the layout for trivial cases — registry-level tests
    // assert the spec exists; this snapshot anchors the layout.
    let src = "check_include_file(sys/types.h HAVE_SYS_TYPES_H \"-D_GNU_SOURCE\")\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(
        formatted,
        @r#"check_include_file(sys/types.h HAVE_SYS_TYPES_H "-D_GNU_SOURCE")"#
    );
}

#[test]
fn configure_package_config_file_kwargs_and_flags_separate_when_wrapping() {
    let src = "configure_package_config_file(MyLibConfig.cmake.in MyLibConfig.cmake INSTALL_DESTINATION ${CMAKE_INSTALL_LIBDIR}/cmake/MyLib PATH_VARS CMAKE_INSTALL_INCLUDEDIR CMAKE_INSTALL_LIBDIR NO_SET_AND_CHECK_MACRO NO_CHECK_REQUIRED_COMPONENTS_MACRO)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r"
    configure_package_config_file(
      MyLibConfig.cmake.in MyLibConfig.cmake
      INSTALL_DESTINATION ${CMAKE_INSTALL_LIBDIR}/cmake/MyLib
      PATH_VARS CMAKE_INSTALL_INCLUDEDIR CMAKE_INSTALL_LIBDIR
      NO_SET_AND_CHECK_MACRO
      NO_CHECK_REQUIRED_COMPONENTS_MACRO)
    ");
}

#[test]
fn write_basic_package_version_file_arch_independent_flag_separates() {
    // The canonical "release a CMake package" pattern: ARCH_INDEPENDENT
    // should land on its own line as a flag, distinct from the VERSION
    // and COMPATIBILITY kwargs.
    let src = "write_basic_package_version_file(MyLibConfigVersion.cmake VERSION 2.4.1 COMPATIBILITY SameMajorVersion ARCH_INDEPENDENT)\n";
    let config = Config {
        line_width: 60,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    write_basic_package_version_file(
      MyLibConfigVersion.cmake
      VERSION 2.4.1
      COMPATIBILITY SameMajorVersion
      ARCH_INDEPENDENT)
    ");
}

#[test]
fn pkg_check_modules_recognizes_quiet_required_imported_target_flags() {
    let src =
        "pkg_check_modules(MYDEPS REQUIRED IMPORTED_TARGET libssl libcrypto libpng libjpeg)\n";
    let config = Config {
        line_width: 50,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    pkg_check_modules(
      MYDEPS
      REQUIRED
      IMPORTED_TARGET libssl libcrypto libpng libjpeg)
    ");
}

#[test]
fn find_package_handle_standard_args_rich_kwargs_and_flags() {
    // The kwarg+flag surface most every CMake project uses through a
    // FindFoo.cmake module. REQUIRED_VARS takes a list, VERSION_VAR
    // takes one value, and HANDLE_VERSION_RANGE / HANDLE_COMPONENTS /
    // CONFIG_MODE are all separate flags that should each land on
    // their own line.
    let src = "find_package_handle_standard_args(MyLib REQUIRED_VARS MyLib_INCLUDE_DIR MyLib_LIBRARY VERSION_VAR MyLib_VERSION HANDLE_VERSION_RANGE HANDLE_COMPONENTS CONFIG_MODE)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r"
    find_package_handle_standard_args(
      MyLib
      REQUIRED_VARS MyLib_INCLUDE_DIR MyLib_LIBRARY
      VERSION_VAR MyLib_VERSION
      HANDLE_VERSION_RANGE
      HANDLE_COMPONENTS
      CONFIG_MODE)
    ");
}

#[test]
fn gtest_add_tests_sister_to_gtest_discover_tests() {
    // gtest_add_tests has pargs: 0 (everything is kwargs/flags), where
    // gtest_discover_tests has pargs: 1 (the target). Both should
    // recognise their kwargs and flags identically.
    let src = "gtest_add_tests(TARGET my_test_target SOURCES test1.cc test2.cc test3.cc EXTRA_ARGS --color=yes WORKING_DIRECTORY ${CMAKE_CURRENT_BINARY_DIR} TEST_PREFIX MyLib. SKIP_DEPENDENCY)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r"
    gtest_add_tests(
      TARGET my_test_target
      SOURCES test1.cc test2.cc test3.cc
      EXTRA_ARGS --color=yes
      WORKING_DIRECTORY ${CMAKE_CURRENT_BINARY_DIR}
      TEST_PREFIX MyLib.
      SKIP_DEPENDENCY)
    ");
}

#[test]
fn cmake_parse_arguments_high_pargs_count_packs_when_wrapping() {
    // pargs: "4+" — exercises a shape that no other tested command
    // uses. The four required positionals (prefix, options, one_value,
    // multi_value) plus ${ARGN} sentinel should pack into the
    // available width.
    let src = "cmake_parse_arguments(ARG \"VERBOSE;OPTIONAL\" \"DESTINATION;COMPONENT\" \"SOURCES;DEPENDS\" ${ARGN})\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    cmake_parse_arguments(ARG "VERBOSE;OPTIONAL" "DESTINATION;COMPONENT"
                          "SOURCES;DEPENDS" ${ARGN})
    "#);
}

#[test]
fn externalproject_add_step_kwargs_separate_when_wrapping() {
    // Sister of the already-tested ExternalProject_Add but with
    // pargs: 2 (project name + step name) and a smaller kwarg surface.
    let src = "ExternalProject_Add_Step(myExtProj custom_step COMMAND ${CMAKE_COMMAND} -E echo \"Hello\" DEPENDEES build DEPENDERS install BYPRODUCTS hello.txt WORKING_DIRECTORY ${CMAKE_CURRENT_BINARY_DIR} ALWAYS TRUE)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    externalproject_add_step(
      myExtProj custom_step
      COMMAND ${CMAKE_COMMAND} -E echo "Hello"
      DEPENDEES build
      DEPENDERS install
      BYPRODUCTS hello.txt
      WORKING_DIRECTORY ${CMAKE_CURRENT_BINARY_DIR}
      ALWAYS TRUE)
    "#);
}

#[test]
fn cpack_add_component_recognizes_flags_and_kwargs() {
    // cpack_add_component carries four flags (HIDDEN, REQUIRED, DISABLED,
    // DOWNLOADED) alongside seven kwargs. Without the spec, the flags
    // would pack into the positional list; with it, they each get their
    // own line under wrap pressure.
    let src = "cpack_add_component(my_component DISPLAY_NAME \"My Component\" DESCRIPTION \"An example component\" GROUP runtime DEPENDS core utils INSTALL_TYPES Full Developer DOWNLOADED ARCHIVE_FILE my_component.zip)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    cpack_add_component(
      my_component
      DISPLAY_NAME "My Component"
      DESCRIPTION "An example component"
      GROUP runtime
      DEPENDS core utils
      INSTALL_TYPES Full Developer
      DOWNLOADED
      ARCHIVE_FILE my_component.zip)
    "#);
}

#[test]
fn cpack_ifw_configure_component_kwargs_separate_when_wrapping() {
    // CPackIFW's configure_component has a large surface (5 flags, 18
    // kwargs). This test exercises a representative slice and confirms
    // the spec recognises the COMMON / ESSENTIAL / VIRTUAL flags
    // alongside the NAME / VERSION / DEPENDENCIES kwargs.
    let src = "cpack_ifw_configure_component(my_component COMMON ESSENTIAL NAME my.component VERSION 1.2.3 DEPENDENCIES core utils SCRIPT install.qs)\n";
    let formatted = format_source(src, &Config::default()).unwrap();
    insta::assert_snapshot!(formatted, @r"
    cpack_ifw_configure_component(
      my_component
      COMMON
      ESSENTIAL
      NAME my.component
      VERSION 1.2.3
      DEPENDENCIES core utils
      SCRIPT install.qs)
    ");
}

#[test]
fn fixup_bundle_recognizes_ignore_item_kwarg() {
    // fixup_bundle takes three positionals (app, libs, dirs) plus an
    // optional IGNORE_ITEM kwarg. The kwarg should break to its own
    // line under wrap pressure even when the positionals fit packed.
    let src = "fixup_bundle(${MY_APP} \"plugin1.dylib;plugin2.dylib\" \"/usr/local/lib;/opt/lib\" IGNORE_ITEM vcredist_x86.exe vcredist_x64.exe)\n";
    let config = Config {
        line_width: 50,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r#"
    fixup_bundle(
      ${MY_APP} "plugin1.dylib;plugin2.dylib"
      "/usr/local/lib;/opt/lib"
      IGNORE_ITEM vcredist_x86.exe vcredist_x64.exe)
    "#);
}

#[test]
fn android_add_test_data_kwargs_separate_when_wrapping() {
    // android_add_test_data has seven kwargs, including the variadic
    // FILES / LIBS / NO_LINK_REGEX. Wrap pressure should give each
    // section its own header line.
    let src = "android_add_test_data(my_test FILES data1.txt data2.txt LIBS foo.so bar.so DEVICE_OBJECT_STORE /sdcard/data DEVICE_TEST_DIR /sdcard/test NO_LINK_REGEX .*\\.so)\n";
    let config = Config {
        line_width: 60,
        ..Config::default()
    };
    let formatted = format_source(src, &config).unwrap();
    insta::assert_snapshot!(formatted, @r"
    android_add_test_data(
      my_test
      FILES data1.txt data2.txt
      LIBS foo.so bar.so
      DEVICE_OBJECT_STORE /sdcard/data
      DEVICE_TEST_DIR /sdcard/test
      NO_LINK_REGEX .*\.so)
    ");
}

// --- Existing tests ---

#[test]
fn bracket_arguments_force_multiline_layout() {
    let src = "set(VAR [==[\nline one\nline two\n]==])\n";

    let formatted = format_source(src, &Config::default()).unwrap();

    insta::assert_snapshot!(formatted, @"
    set(VAR
        [==[
    line one
    line two
    ]==])
    ");
    assert!(cmakefmt::semantic::semantic_equivalent(src, &formatted));
    assert_eq!(
        format_source(&formatted, &Config::default()).unwrap(),
        formatted
    );
}

// --- Built-in command spec coverage ---

#[test]
fn execute_process_quiet_and_strip_flags_are_recognized() {
    let source = "execute_process(\n  COMMAND \"${tool}\" --check\n  OUTPUT_VARIABLE found\n  OUTPUT_STRIP_TRAILING_WHITESPACE\n  ERROR_QUIET\n)\n";
    let config = Config {
        max_pargs_hwrap: 0,
        enable_markup: false,
        ..Config::default()
    };

    let formatted = format_source(source, &config).unwrap();

    insta::assert_snapshot!(formatted, @r#"
    execute_process(
      COMMAND
        "${tool}"
        --check
      OUTPUT_VARIABLE
        found
      OUTPUT_STRIP_TRAILING_WHITESPACE
      ERROR_QUIET)
    "#);
    assert!(cmakefmt::semantic::semantic_equivalent(source, &formatted));
    assert_eq!(format_source(&formatted, &config).unwrap(), formatted);
}

#[test]
fn execute_process_command_echo_and_encoding_take_a_value() {
    let source = "execute_process(COMMAND some_tool --check OUTPUT_VARIABLE out ENCODING UTF-8 COMMAND_ECHO STDERR ERROR_QUIET COMMAND_ERROR_IS_FATAL ANY)\n";

    let formatted = format_source(source, &Config::default()).unwrap();

    insta::assert_snapshot!(formatted, @r"
    execute_process(
      COMMAND some_tool --check
      OUTPUT_VARIABLE out
      ENCODING UTF-8
      COMMAND_ECHO STDERR
      ERROR_QUIET
      COMMAND_ERROR_IS_FATAL ANY)
    ");
    assert!(cmakefmt::semantic::semantic_equivalent(source, &formatted));
    assert_eq!(
        format_source(&formatted, &Config::default()).unwrap(),
        formatted
    );
}
