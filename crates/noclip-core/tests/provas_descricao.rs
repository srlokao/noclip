#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod comum;

use comum::acao::{acao, plano};
use comum::{ResultadoProva, ler_provas};
use noclip_core::plano::{describe_plan, icon_for};

#[test]
fn descricao_e_icone_iguais_ao_python() {
    let (mut descricoes, mut icones) = (0, 0);
    for caso in ler_provas("brain") {
        let ResultadoProva::Saida(saida) = &caso.resultado else {
            continue;
        };
        match caso.funcao.as_str() {
            "describe" => {
                let obtido = describe_plan(&plano(&caso.entrada["a"]));
                assert_eq!(Some(obtido.as_str()), saida.as_str(), "{:?}", caso.entrada);
                descricoes += 1;
            }
            // Nas provas, um lote pede ícone só para cair no padrão; o contrato não permite.
            "icon_for" if !format!("{:?}", caso.entrada).contains("\"steps\"") => {
                let obtido = icon_for(&acao(&caso.entrada["a"])).nome();
                assert_eq!(Some(obtido), saida.as_str(), "{:?}", caso.entrada);
                icones += 1;
            }
            _ => {}
        }
    }
    assert!(descricoes >= 20 && icones >= 200, "{descricoes} {icones}");
}
