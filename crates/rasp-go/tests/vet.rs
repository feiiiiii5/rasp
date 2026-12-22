use rasp_go::{Source, vet};

fn findings(sources: &[(&str, &str)]) -> Vec<(String, usize, String)> {
    let files: Vec<_> = sources
        .iter()
        .map(|(name, text)| Source { name, text })
        .collect();
    vet(&files)
        .into_iter()
        .map(|finding| (finding.file, finding.line, finding.message))
        .collect()
}

fn check(sources: &[(&str, &str)]) {
    let mut wanted = Vec::new();
    for (name, text) in sources {
        for (index, line) in text.lines().enumerate() {
            for message in line.split(" // want ").skip(1) {
                wanted.push(((*name).to_owned(), index + 1, message.to_owned()));
            }
        }
    }
    wanted.sort();
    assert_eq!(findings(sources), wanted);
}

#[test]
fn unreachable_code() {
    check(&[(
        "a.go",
        r#"package a

func after() int {
	return 1
	println() // want unreachable code
	println()
}

func loops(x int) {
	for {
		if x > 1 {
			break
		}
	}
	println()
	for {
	}
	println() // want unreachable code
}

func labels() {
outer:
	for {
		for {
			break outer
		}
	}
	println()
	goto end
	println() // want unreachable code
end:
	println()
}

func panics() {
	func() {
		panic := print
		panic(1)
		println()
	}()
	panic(1)
	println() // want unreachable code
}

func choices(x int) {
	switch x {
	case 1:
		return
	default:
		panic(1)
	}
	println() // want unreachable code
}
"#,
    )]);
}

#[test]
fn a_declared_panic_does_not_end_the_flow() {
    check(&[(
        "a.go",
        "package a\n\nfunc panic(int) {}\n\nfunc a() {\n\tpanic(1)\n\tprintln()\n}\n",
    )]);
}

#[test]
fn struct_tags() {
    check(&[
        (
            "a.go",
            r#"package a

type A struct {
	B int `json:"b"`
	C int `json:"b"` // want struct field C repeats json tag "b" also at a.go:4
	D int `json: "d"` // want struct field tag `json: "d"` not compatible with reflect.StructTag.Get: bad syntax for struct tag value
	e int `json:"e"` // want struct field e has json tag but is not exported
	F int `json:"f, omitempty"` // want struct field tag `json:"f, omitempty"` not compatible with reflect.StructTag.Get: suspicious space in struct tag value
	G int `json:"g",xml:"g"` // want struct field tag `json:"g",xml:"g"` not compatible with reflect.StructTag.Get: key:"value" pairs not separated by spaces
	H int `x` // want struct field tag `x` not compatible with reflect.StructTag.Get: bad syntax for struct tag pair
	i int `json:"-"`
}

type J struct {
	K // want struct field Q repeats json tag "q" also at b.go:4
	L int `json:"k"`
	M int `json:"n"`
	N int `json:"n,omitempty"` // want struct field N repeats json tag "n" also at a.go:17
}

type O struct {
	K // want struct field Q repeats json tag "q" also at b.go:4
}
"#,
        ),
        (
            "b.go",
            r#"package a

type K struct {
	P int `json:"q"`
	Q int `json:"q"` // want struct field Q repeats json tag "q" also at b.go:4
}
"#,
        ),
    ]);
}

#[test]
fn build_constraints() {
    let sources = [
        ("a.go", "package a\n"),
        (
            "b.go",
            "//go:build ignore\n// +build other\n\npackage a\n\n//go:build linux\n",
        ),
        ("c.go", "//go:build ignore\n// +build other\n\npackage a\n"),
    ];
    let finding = |file: &str, line, message: &str| (file.to_owned(), line, message.to_owned());
    assert_eq!(
        findings(&sources),
        [
            finding("b.go", 6, "misplaced //go:build comment"),
            finding("c.go", 2, "+build lines do not match //go:build condition"),
        ]
    );
}

#[test]
fn a_directory_without_a_file_for_this_platform_is_not_checked() {
    check(&[(
        "a.go",
        "//go:build ignore\n\npackage a\n\n//go:build linux\n",
    )]);
}

#[test]
fn directives() {
    check(&[(
        "a.go",
        "//go:debug x=y // want //go:debug directive only valid in package main or test\n\npackage a\n\n//go:noinline\u{a0}x // want invalid space '\\u00a0' in //go:noinline directive\nfunc a() {}\n",
    )]);
}

#[test]
fn test_functions() {
    check(&[(
        "a_test.go",
        r#"package a

import "testing"

func Testlower(t *testing.T) {} // want Testlower has malformed name: first letter after 'Test' must not be lowercase

func TestUpper(t *testing.T) {}

func Testhelper(n int) {}

func Example_Bad() {} // want Example_Bad has malformed example suffix: Bad

func Example_good() int { // want Example_good should return nothing
	// Output: 1 // want output comment block must be the last comment block

	// 2
	return 1
}

type T struct{ Field int }

func (*T) Method() {}

type U struct{ T }

func ExampleT_Method() {}

func ExampleT_Field() {}

func ExampleT_Other() {} // want ExampleT_Other refers to unknown field or method: T.Other

func ExampleTestUpper_Case() {} // want ExampleTestUpper_Case refers to unknown field or method: TestUpper.Case

func ExampleU_Method() {}

func ExampleT_good() {}
"#,
    )]);
}

#[test]
fn calls() {
    check(&[(
        "a.go",
        r#"package a

import (
	"errors"
	"fmt"
	"sync/atomic"
	"time"
)

func a(x []int, n int32, start time.Time) {
	x = append(x) // want append with no values
	fmt.Sprintf("a") // want result of fmt.Sprintf call not used
	fmt.Println("a")
	n = atomic.AddInt32(&n, 1) // want direct assignment to atomic value
	m := atomic.AddInt32(&n, 1)
	defer fmt.Println(m, time.Since(start)) // want call to time.Since is not deferred
	defer func() { fmt.Println(time.Since(start)) }()
	func(fmt error) {
		_ = fmt.Error()
	}(errors.New("b"))
	append := func([]int) {}
	append(x)
}
"#,
    )]);
}

#[test]
fn operands() {
    check(&[(
        "a.go",
        r#"package a

const limit = 3

type T struct{ n int }

func (t *T) next() int { t.n++; return t.n }

func a(t *T, x, y int, m map[int]int) bool {
	x = x // want self-assignment of x
	t.n = t.n // want self-assignment of t.n
	m[x] = m[x]
	x, y = y, x
	t.next()
	if x == 1 || y == 1 || x == 1 { // want redundant or: x == 1 || x == 1
		return x != 1 || x != limit // want suspect or: x != 1 || x != limit
	}
	return t.next() == 1 && t.next() == 1
}
"#,
    )]);
}

#[test]
fn a_package_that_does_not_parse_is_not_checked() {
    check(&[
        (
            "a.go",
            "package a\n\nfunc a() int {\n\treturn 1\n\tprintln()\n}\n",
        ),
        ("b.go", "package a\n\nfunc {\n"),
    ]);
}

#[test]
fn comparisons_of_functions_with_nil() {
    check(&[(
        "a.go",
        r#"package a

func f() {}

func a(g func()) bool {
	if f == nil { // want comparison of function f == nil is always false
		return nil != f // want comparison of function f != nil is always true
	}
	return g == nil
}
"#,
    )]);
}

#[test]
fn methods_with_a_well_known_name() {
    check(&[(
        "a.go",
        r#"package a

import (
	"encoding/xml"
	"fmt"
	"io"
)

type T struct{}

func (T) Seek(at int64) error { return nil } // want method Seek(at int64) error should have signature Seek(int64, int) (int64, error)

func (T) Scan(rows int) error { return nil }

func (T) ReadByte() byte { return 0 } // want method ReadByte() byte should have signature ReadByte() (byte, error)

func (T) MarshalXML(e *xml.Encoder) error { return nil } // want method MarshalXML(e *xml.Encoder) error should have signature MarshalXML(*xml.Encoder, xml.StartElement) error

func (T) Format(s fmt.State, verb rune) {}

func (T) WriteTo(w io.Writer) (n int64, err error) { return 0, nil }

func (T) Is(other T) bool { return true }

type E struct{}

func (*E) Error() string { return "" }

func (*E) Is(other E) bool { return true } // want method Is(other a.E) bool should have signature Is(error) bool

func (*E) As(target interface{}) bool { return true }

func (E) Unwrap() {}

func (*E) Unwrap2() {}

type I interface {
	error
	Unwrap() int // want method Unwrap() should have signature Unwrap() error or Unwrap() []error
}
"#,
    )]);
}
