use oxc_ast::ast::{Function, FunctionType, Program, VariableDeclaration, VariableDeclarationKind};
use oxc_ast_visit::{Visit, walk};
use oxc_diagnostics::OxcDiagnostic;
use oxc_syntax::scope::ScopeFlags;

const MEANING_CHECKS: [&str; 31] = [
    "1015", "1016", "1029", "1036", "1038", "1039", "1040", "1047", "1049", "1051", "1063", "1092",
    "1093", "1094", "1095", "1147", "1183", "1194", "1221", "1222", "1248", "1257", "1316", "1319",
    "1354", "1545", "1546", "18010", "18019", "2206", "2207",
];

const MODIFIER_PAIR: &str = "1243";
const ACCESSOR_PAIR: &str = "'accessor' modifier";

pub fn prettier_formats(program: &Program<'_>, diagnostics: &[OxcDiagnostic]) -> bool {
    diagnostics.iter().all(is_meaning_check) && !EstreeRejects::any(program)
}

fn is_meaning_check(diagnostic: &OxcDiagnostic) -> bool {
    if diagnostic.code.scope.as_deref() != Some("TS") {
        return false;
    }
    match diagnostic.code.number.as_deref() {
        Some(MODIFIER_PAIR) => !diagnostic.message.starts_with(ACCESSOR_PAIR),
        Some(code) => MEANING_CHECKS.contains(&code),
        None => false,
    }
}

#[derive(Default)]
struct EstreeRejects {
    found: bool,
}

impl EstreeRejects {
    fn any(program: &Program<'_>) -> bool {
        let mut visitor = Self::default();
        visitor.visit_program(program);
        visitor.found
    }
}

impl<'a> Visit<'a> for EstreeRejects {
    fn visit_function(&mut self, it: &Function<'a>, flags: ScopeFlags) {
        let declaration = matches!(
            it.r#type,
            FunctionType::FunctionDeclaration | FunctionType::TSDeclareFunction
        );
        let declared = it.declare && (it.body.is_some() || it.r#async || it.generator);
        if declaration && (declared || (it.generator && it.body.is_none())) {
            self.found = true;
            return;
        }
        walk::walk_function(self, it, flags);
    }

    fn visit_variable_declaration(&mut self, it: &VariableDeclaration<'a>) {
        let untyped_allowed =
            !matches!(it.kind, VariableDeclarationKind::Let | VariableDeclarationKind::Var);
        if it.declare
            && it.declarations.iter().any(|declarator| {
                declarator.init.is_some()
                    && (!untyped_allowed || declarator.type_annotation.is_some())
            })
        {
            self.found = true;
            return;
        }
        walk::walk_variable_declaration(self, it);
    }
}
