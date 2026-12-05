//! Restricciones del acabado que se aplican al editar una pasada.
use vectorio_core::volumetric::Pass;

pub fn normalize_echo(pass: &mut Pass) {
    if pass.finish.echo_count > 0 && pass.finish.echo_mm.abs() < 0.02 {
        pass.finish.echo_mm = 0.02;
    }
}
