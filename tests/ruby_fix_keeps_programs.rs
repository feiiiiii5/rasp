use std::path::PathBuf;
use std::process::Command;

fn rubocop() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RASP_PARITY_RUBOCOP") {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "RASP_PARITY_RUBOCOP must point at the official rubocop in CI"
    );
    None
}

fn fixed(source: &str) -> Option<String> {
    let rubocop = rubocop()?;
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    write("a.rb", source);
    write(
        ".rubocop.yml",
        "require: ./cops.rb\nAllCops:\n  NewCops: disable\n",
    );
    write(
        "cops.rb",
        "module Example
  class Broken < RuboCop::Cop::Base
    extend RuboCop::Cop::AutoCorrector

    def on_send(node)
      return unless node.method?(:old)

      add_offense(node, message: 'Write new.') { |corrector| corrector.replace(node, 'new(') }
    end
  end
end
",
    );
    drop(
        Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["lint", "--fix", "a.rb"])
            .current_dir(dir.path())
            .env("RASP_RUBOCOP", rubocop)
            .env("RASP_NO_CACHE", "1")
            .env_remove("GITHUB_ACTIONS")
            .output()
            .unwrap(),
    );
    Some(std::fs::read_to_string(dir.path().join("a.rb")).unwrap())
}

fn assert_fixed(source: &str, expected: &str) {
    if let Some(fixed) = fixed(source) {
        assert_eq!(fixed, expected);
    }
}

#[test]
fn an_escaped_interpolation_in_a_regexp_stays_escaped() {
    assert_fixed(
        "# frozen_string_literal: true\n\nputs(/[^#\\{b}]/, /\\A[#\\{]/, /a\\'b/)\n",
        "# frozen_string_literal: true\n\nputs(/[^#\\{b}]/, /\\A[#\\{]/, /a'b/)\n",
    );
}

#[test]
fn a_fix_that_breaks_the_syntax_is_left_out() {
    assert_fixed(
        "# frozen_string_literal: true\n\nputs \"a\"\nold 1\n",
        "# frozen_string_literal: true\n\nputs 'a'\nold 1\n",
    );
}

#[test]
fn a_fix_that_breaks_the_syntax_is_left_out_with_windows_line_ends() {
    let source = "# frozen_string_literal: true\r\n\r\nputs \"a\"\r\nold 1\r\n";
    if let Some(fixed) = fixed(source) {
        assert_eq!(
            fixed.replace("\r\n", "\n"),
            "# frozen_string_literal: true\n\nputs 'a'\nold 1\n"
        );
    }
}

#[test]
fn assertions_and_operators_keep_their_operands() {
    let source = "# frozen_string_literal: true

describe 'x' do
  it 'adds' do
    result = 1 + 1
    result.should == 2
    result.should_not == nil
    result.should != nil
    expect(result).to be == nil
    insist { result } == 'two'
    result.should === 2
  end
end
";
    assert_fixed(source, source);
}

#[test]
fn code_next_to_an_access_modifier_stays() {
    assert_fixed(
        "class A; private; X = 1; end\n",
        "class A\n  private\n\n  X = 1\nend\n",
    );
}

#[test]
fn local_variables_of_a_settings_file_stay() {
    let source = "# frozen_string_literal: true

http_path = '/'
css_dir = 'public/stylesheets'
output_style = :compressed
";
    assert_fixed(source, source);
}

#[test]
fn values_and_places_stay_as_written() {
    let source = "# frozen_string_literal: true

eval('raise', nil, 'template.erb', 40)
list = 1, *[2, 3]
text = '%s %s' % %w[a b]
(first, _), last = [1, 2], 3
puts list, text, first, last
";
    assert_fixed(
        source,
        &source.replace("(first, _), last", "(first,), last"),
    );
}
