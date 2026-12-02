//! O Telegram recusa `sendMessage` acima de 4096 caracteres. O corte é feito em
//! quebra de linha, nunca no meio de uma tag HTML (a listagem usa `<b>` e `<i>`
//! por linha; cortar por índice cru trocaria um erro por outro).

const LIMITE_TELEGRAM: usize = 4096;
const MARGEM: usize = 96; // sobra para o sufixo de paginação

pub fn fatiar_mensagem(texto: &str, limite: usize) -> Vec<String> {
    if texto.chars().count() <= limite {
        return vec![texto.to_string()];
    }

    let mut partes = Vec::new();
    let mut atual = String::new();
    let mut atual_len = 0usize;

    for linha in texto.split('\n') {
        // Linha única maior que o limite: trunca com reticências em vez de
        // estourar o envio.
        let mut segura = linha.to_string();
        let mut len = segura.chars().count();
        if len > limite {
            segura = linha.chars().take(limite - 1).collect::<String>() + "…";
            len = limite;
        }

        if atual_len + len + 1 > limite {
            if !atual.is_empty() {
                partes.push(std::mem::take(&mut atual));
            }
            atual = segura;
            atual_len = len;
        } else if atual.is_empty() {
            atual = segura;
            atual_len = len;
        } else {
            atual.push('\n');
            atual.push_str(&segura);
            atual_len += len + 1;
        }
    }
    if !atual.is_empty() {
        partes.push(atual);
    }
    partes
}

/// Fatias já com o sufixo `(i/n)` quando há mais de uma.
pub fn partes_para_envio(texto: &str) -> Vec<String> {
    let partes = fatiar_mensagem(texto, LIMITE_TELEGRAM - MARGEM);
    let total = partes.len();
    partes
        .into_iter()
        .enumerate()
        .map(|(i, p)| {
            if total > 1 {
                format!("{p}\n\n<i>({}/{total})</i>", i + 1)
            } else {
                p
            }
        })
        .collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn texto_curto_passa_inteiro() {
        assert_eq!(fatiar_mensagem("oi", 100), vec!["oi".to_string()]);
    }

    #[test]
    fn corta_em_quebra_de_linha() {
        let texto = (0..50).map(|i| format!("<b>linha {i}</b>")).collect::<Vec<_>>().join("\n");
        let partes = fatiar_mensagem(&texto, 100);
        assert!(partes.len() > 1);
        for p in &partes {
            assert!(p.chars().count() <= 100);
            assert_eq!(p.matches("<b>").count(), p.matches("</b>").count());
        }
        assert_eq!(partes.join("\n"), texto);
    }

    #[test]
    fn linha_gigante_e_truncada_sem_quebrar_utf8() {
        let texto = format!("{}\nfim", "ç".repeat(300));
        let partes = fatiar_mensagem(&texto, 100);
        assert!(partes[0].ends_with('…'));
        assert_eq!(partes[0].chars().count(), 100);
        assert_eq!(partes.last().map(String::as_str), Some("fim"));
    }

    #[test]
    fn sufixo_de_paginacao_so_com_varias_partes() {
        assert_eq!(partes_para_envio("curto"), vec!["curto".to_string()]);
        let longo = (0..400).map(|i| format!("linha numero {i} com algum texto")).collect::<Vec<_>>().join("\n");
        let partes = partes_para_envio(&longo);
        assert!(partes.len() > 1);
        assert!(partes[0].ends_with(&format!("<i>(1/{})</i>", partes.len())));
    }
}
