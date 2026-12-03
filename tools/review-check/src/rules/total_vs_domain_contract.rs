//! Rule `total-vs-domain-contract` (AST part).
//!
//! A `pub` function taking `&str` must have a doc comment stating its
//! contract: totality (never panics for any input) and the input domain on
//! which stronger guarantees (parity with another implementation) hold.
//! Violation: `pub fn` (free or impl method) with a `&str` parameter and no
//! `#[doc]` attribute.

use super::{line_of, Candidate, Rule};
use quote::ToTokens;
use syn::visit::Visit;

pub struct TotalVsDomainContract;

// ==== Helpers ====

/// True if the signature has a `&str` (or `&String`) parameter.
fn takes_str(sig: &syn::Signature) -> bool {
    sig.inputs.iter().any(|arg: &syn::FnArg| match arg {
        syn::FnArg::Typed(p) => {
            let ty = p.ty.to_token_stream().to_string().replace(' ', "");
            ty.contains("&str") || ty.contains("&String")
        }
        _ => false,
    })
}

fn candidate_for(vis: &syn::Visibility, sig: &syn::Signature, attrs: &[syn::Attribute]) -> bool {
    let is_pub = matches!(vis, syn::Visibility::Public(_));
    let has_doc = attrs
        .iter()
        .any(|a: &syn::Attribute| a.path().is_ident("doc"));
    is_pub && takes_str(sig) && !has_doc
}

struct Visitor {
    out: Vec<Candidate>,
}

// The free function and the impl method are judged by the same predicate, so the
// two `Visit` hooks come from one macro body (`rules::fn_pair_visitor!`): the
// predicate stays written once, and nothing is duplicated in the scanned AST.
fn_pair_visitor!(
    Visitor,
    (self, item),
    pre: {
        if candidate_for(&item.vis, &item.sig, &item.attrs) {
            self.out.push(Candidate {
                line: line_of(&item.sig.ident),
                violation: true,
            });
        }
    },
    post: {},
);

impl Rule for TotalVsDomainContract {
    fn id(&self) -> &'static str {
        "total-vs-domain-contract"
    }

    fn candidates(&self, ast: &syn::File, _src: &str) -> Vec<Candidate> {
        let mut v = Visitor { out: Vec::new() };
        v.visit_file(ast);
        v.out
    }
}
