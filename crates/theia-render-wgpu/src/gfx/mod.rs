//! Reusable GPU building blocks for Theia.
//!
//! Windowing, egui, and event-loop lifecycle code lives in the binary crate's
//! application module so a future headless CLI can depend on these resources.

pub mod difference_map;
pub mod hdr_metadata;
pub mod pipeline;
pub mod swapchain;
pub mod texture;
pub mod ui_layer;

/// What the tests of the shaders' uniforms and constants read off WGSL.
#[cfg(test)]
mod shader_checks {
    use naga::{Expression, Literal, Module, TypeInner};

    pub fn parse(source: &str) -> Module {
        naga::front::wgsl::parse_str(source).expect("shader parses")
    }

    /// A struct's members with their offsets, and its size.
    pub fn struct_layout(module: &Module, name: &str) -> (Vec<(String, usize)>, usize) {
        let (members, span) = module
            .types
            .iter()
            .find_map(|(_, ty)| match (&ty.name, &ty.inner) {
                (Some(found), TypeInner::Struct { members, span }) if found == name => {
                    Some((members, *span as usize))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("shader declares {name}"));
        let offsets = members
            .iter()
            .map(|member| {
                (
                    member.name.clone().unwrap_or_default(),
                    member.offset as usize,
                )
            })
            .collect();
        (offsets, span)
    }

    /// The value of a constant.
    pub fn constant(module: &Module, name: &str) -> Literal {
        let (_, constant) = module
            .constants
            .iter()
            .find(|(_, constant)| constant.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("shader defines {name}"));
        match module.global_expressions[constant.init] {
            Expression::Literal(literal) => literal,
            ref other => panic!("{name} is {other:?}"),
        }
    }
}
