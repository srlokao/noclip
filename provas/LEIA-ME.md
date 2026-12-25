# Provas comportamentais (Python → Rust)

Cada arquivo `*.jsonl` nesta pasta guarda respostas das funções puras da primeira versão do Noclip, que era em Python, gravadas a partir das suítes de teste (com simuladores, sem dados pessoais, sem rede e sem janelas reais).

As gravações não mudam mais. Se uma regra mudar de propósito, corrija aqui o caso que ela afeta e diga o motivo no commit.

## Arquivos

- `politica.jsonl`: `decide`, `_norm`
- `atalhos.jsonl`: `resolve`, `target`, `tab_step`, `control_steps`, `search_prefix`, `asks_active_title`, `_fold`, `_key`
- `brain.jsonl`: `parse_plan`, `describe`, `icon_for`, `point`
- `prompt.jsonl`: `build_fazer` e a constante `SYSTEM_FAZER`
- `decisoes.jsonl`: `candidate`, `payload`, `selected`, `parse`
- `janelas.jsonl`: `_fold`, `_best_match`, `_build_catalog`
- `texto.jsonl`: amostra sorteada: normalizações, separação em palavras, caracteres e `SequenceMatcher.ratio`.
- `politica_unicode.jsonl` (`decide`), `atalhos_unicode.jsonl` (`resolve`, `target`) e `janelas_unicode.jsonl` (`_build_catalog`): marcas, emojis, números e letras incomuns ao lado das palavras das regras.
- `constantes.jsonl`: regras, listas e textos dos módulos (`{"modulo","constante","valor"}`), para comparar item a item. Apagar uma palavra de uma lista não passa despercebido, mesmo sem caso para ela.
- `capsula.jsonl`: 400 roteiros sorteados do estado da cápsula (`noclip.Controller` + `Machine`).

Todos os arquivos são UTF-8 (sem BOM), fim de linha `\n`, `ensure_ascii=False`, um objeto JSON por linha, sem linhas repetidas e em ordem estável (por função e texto canônico).

## Formato de cada linha

Sucesso (ou constante):
```json
{"funcao":"nome","entrada":{"param":...},"saida":...}
```

Erro (exceção lançada pela função):
```json
{"funcao":"nome","entrada":{"param":...},"erro":{"tipo":"ValueError","mensagem":"..."}}
```

- `entrada` é um objeto com os nomes exatos dos parâmetros da função (já com valores padrão preenchidos).
- Para constantes do módulo (como `SYSTEM_FAZER`), `entrada` é `{}` e `saida` contém o valor da constante.
- Para `atalhos.resolve`, quando o teste passa funções preguiçosas em `apps` ou `windows`, o gravador registra a lista retornada caso ela tenha sido consultada, ou `[]` caso a função não tenha precisado consultá-la.

## Tipos Python codificados em JSON estrito

O JSON gerado usa `allow_nan=False` (compatível com `serde_json`). Tipos do Python que não existem diretamente em JSON usam um objeto marcado pela chave `"$tipo"`:

| Tipo Python | Representação JSON |
|---|---|
| `float("nan")` | `{"$tipo":"float","valor":"NaN"}` |
| `float("inf")` | `{"$tipo":"float","valor":"Infinity"}` |
| `float("-inf")` | `{"$tipo":"float","valor":"-Infinity"}` |
| `tuple` | `{"$tipo":"tupla","itens":[...]}` |
| `set` | `{"$tipo":"conjunto","itens":[...]}` (itens em ordem canônica) |
| `frozenset` | `{"$tipo":"frozenset","itens":[...]}` (itens em ordem canônica) |
| `re.Pattern` | `{"$tipo":"regex","padrao":"...","flags":32}` |
| `dataclass` | `{"$tipo":"dataclass","modulo":"politica","classe":"Decision","campos":{...}}` |
| `dict` com chave `"$tipo"` ou chave não-string | `{"$tipo":"dict","pares":[[k,v],...]}` |

Dataclasses usadas nas provas:
- `politica.Decision` (`level`, `question`, `detail`, `ok_label`, `icon`, `effect`)
- `janelas.TabInfo` (`id`, `window_id`, `title`, `active`)
- `janelas.WindowInfo` (`id`, `hwnd`, `pid`, `title`, `app`, `minimized`, `active`, `rect`)
- `uia.UIElement` (`element_id`, `role`, `name`, `rect`, `rel_rect`, `clickable`, `patterns`, `states`, `runtime_id`)
