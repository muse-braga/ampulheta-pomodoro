# Ampulheta Pomodoro

Uma ampulheta de mesa moderna 3D, ultra realista, sozinha na sua tela do Windows —
sem janela, sem painel, sem botões. Só o objeto, sobre fundo transparente,
como se estivesse apoiado na mesa.

![Licença MIT](https://img.shields.io/badge/licença-MIT-blue)

## Como usar

- **Scroll sobre ela** vira a ampulheta e começa a fase. Virar de novo
  inverte o tempo decorrido e o restante, como uma ampulheta de verdade.
- **Arrastar** move; **bordas e cantos** redimensionam (proporção travada).
- **Descansar o mouse** mostra o tempo restante e a fase.
- **Botão direito** abre o menu: pausar (ela deita de lado), reiniciar,
  pular, zerar, som, configurações, sempre no topo e fechar. O mesmo menu
  fica no ícone da bandeja do sistema.
- Quando a areia zera, um sino de latão toca e a próxima fase espera a sua
  virada. Ela nunca avança sozinha.

Padrão: 25 min de foco, 5 de pausa curta e 15 de pausa longa após 2 blocos.
A quantidade de areia é proporcional à fase (o excedente fica visível no
reservatório na janelinha da placa de madeira) e o fluxo é sempre o mesmo. Tempos, volume
e comportamento são configuráveis pelo menu.

Ela fica sempre no topo, some quando outro app está em tela cheia, lembra
posição e tamanho, e ao fechar e reabrir volta como estava: deitada,
esperando você retomar. O tempo não conta com o app fechado nem com o PC
suspenso.

## Download

Nas [releases](https://github.com/matheusbragaalmeida/ampulheta-pomodoro/releases):

- **Instalador** (`AmpulhetaPomodoro-Setup.exe`): atalho no menu Iniciar e
  desinstalador limpo. Iniciar com o Windows vem desligado e pode ser ligado
  nas configurações.
- **Portátil** (`ampulheta-pomodoro.exe`): um executável único, sem instalar.

> **Aviso do SmartScreen:** como o app não tem certificado de assinatura
> pago, o Windows pode mostrar "O Windows protegeu o seu PC / editor
> desconhecido" na primeira execução, nos dois formatos. É esperado para
> software independente sem assinatura. Para continuar: **Mais informações →
> Executar assim mesmo**. O código-fonte completo está neste repositório.

## Tecnologia

Rust + [winit](https://github.com/rust-windowing/winit) +
[wgpu](https://wgpu.rs) (WGSL). Geometria procedural por revolução,
materiais PBR simplificados com ambiente de softbox, vidro com fresnel e
reflexo, areia híbrida: superfícies deformáveis (funil, monte com cratera,
poças ao deitar) e 8192 partículas em compute shader na GPU. Sons 100%
sintetizados em código. Qualidade ultra sempre; parada, ela não renderiza.

A especificação completa está em [docs/especificacao.md](docs/especificacao.md).

## Compilar

```powershell
cargo build --release
cargo test
```

Captura offscreen para avaliação visual (sem janela):

```powershell
cargo run --release --bin captura -- foco.png
```

## Licença

[MIT](LICENSE) — uso livre, mantendo o aviso de autoria.
