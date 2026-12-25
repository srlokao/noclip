# Como contribuir

Código, comentários e textos do projeto são em português. Issues e pull requests podem ser em português
ou inglês.

1. Para mudança grande, abra uma issue antes, para combinar o caminho.
2. Faça um fork, crie um branch e mude só o necessário.
3. Rode a verificação e confirme que passou:

   ```powershell
   .\ferramentas\verificar.ps1
   ```

   Os testes abrem janelas por alguns segundos.
4. Abra o pull request dizendo o que mudou, por quê e como você testou.

## Regras do código

- `unwrap`, `expect` e `panic!` só em testes.
- `unsafe` só em `noclip-win` e `noclip-ui`, com um comentário `// SAFETY:` em cada bloco.
- Biblioteca nova só depois de conversar numa issue.
- Teste nunca usa mouse, teclado, microfone nem conta de IA de verdade.
- Nada de títulos de janelas, textos ou imagens da tela em logs.

Os motivos das escolhas estão em [docs/DECISOES.md](docs/DECISOES.md).
