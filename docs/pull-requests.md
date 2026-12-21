# Prévias de pull request

Registradas durante a construção (entrega única, ultra completa, a pedido do
Matheus). Convenções herdadas da skill `iniciar-tarefas` do repositório
aFIRMA, só na parte de commits e PRs: uma responsabilidade por commit, até
200 linhas revisáveis por commit (acima disso, `Motivo do limite:` no corpo),
título Conventional Commits em português, corpo com motivo e efeito, autor
Matheus, co-autoria do agente com `Modelo:` e `Esforço:`, um PR por
responsabilidade com base `main`, aviso acima de 400 linhas revisáveis e sem
palavra de fechamento automático com portão manual pendente.

A publicação inicial em repositório vazio entra como snapshot na `main`
(limitação do conector GitHub: sem histórico local, branches ou binários);
os commits locais pequenos ficam registrados no histórico local e listados
no relatório de entrega. PRs seguintes seguem o template abaixo.

## Template

```markdown
Refs #<n>

## O que
## Por que
## Como
## Mudanças principais
## Como testar
- Ambiente:
- Acesso/dados:
1. Passo
   Esperado: resultado
## Arquivos auxiliares e banco
## Testes executados
## Riscos e recuperação
```

## PRs planejados por responsabilidade

1. `docs(projeto): especificação, README e licença MIT` — especificação
   fechada no grill-me, README com aviso de SmartScreen, LICENSE.
2. `feat(pomodoro): máquina de estados física com testes` — virada inverte
   decorrido/restante, areia é a verdade, pausa deitada, restauração.
3. `feat(render): ampulheta 3D procedural e areia híbrida em GPU` — lathe,
   PBR, vidro, partículas, overlay. Acima de 400 linhas revisáveis: motivo
   é o renderizador ser uma unidade coesa (geometria, shaders e pipelines
   interdependentes); a revisão se apoia nas capturas offscreen e nos testes.
4. `feat(plataforma): bandeja, menu, fullscreen alheio e sons procedurais`.
5. `feat(app): janela transparente, gestos, hover e configurações`.
6. `ci(windows): build, testes, clippy, instalador e portátil`.
