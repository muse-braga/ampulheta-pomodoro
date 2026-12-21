# Ampulheta Pomodoro — especificação

App desktop para Windows: uma ampulheta clássica 3D, ultra realista, sozinha
na tela sobre fundo transparente. A ideia guia é sentir como se houvesse uma
ampulheta real apoiada na mesa: tudo se comporta como o objeto físico.

## Comportamento

- **Só o objeto**: janela transparente, sem moldura, sem painel nem botões
  permanentes, sem botão na barra de tarefas. Ícone na bandeja do sistema.
- **Virar**: um toque de scroll sobre ela dispara a virada completa animada
  no sentido do scroll; toques extras durante a animação são ignorados.
  Virar inverte tempo decorrido e restante, como uma ampulheta real
  (foco com 10 min decorridos e 15 restantes vira para 10 restantes).
  Clique não pausa nem vira.
- **A areia é a verdade**: quando a areia zera, a fase conta como concluída
  mesmo se o tempo real diferir do programado. Toca o sino, o bloco entra na
  contagem e a próxima fase fica pronta, esperando a virada para começar.
  Nunca avança sozinha.
- **Areia proporcional, fluxo igual**: a quantidade de areia é proporcional à
  duração da fase e o fluxo é sempre o mesmo. Padrão: foco 25 min (ampulheta
  cheia), pausa curta 5 min (1/5), pausa longa 15 min (3/5) após 2 blocos.
  O excedente fica guardado em um reservatório visível na base de madeira.
  A areia é preta fina e não muda de cor por fase.
- **Mover e redimensionar**: arrastar com o botão esquerdo levanta a
  ampulheta (sombra afasta, leve inclinação, areia reage) e pousa com balanço
  curto; o tempo continua correndo. Bordas e cantos invisíveis
  redimensionam, com o cursor mudando e a proporção travada.
- **Hover**: descansar o mouse sobre ela por ~0,5 s mostra só o tempo
  restante e a fase atual.
- **Menu** (botão direito e bandeja): próxima fase e blocos concluídos no
  topo; pausar/retomar, reiniciar fase, pular fase, zerar ciclo, som,
  configurações, sempre no topo (desligável) e fechar.
- **Pausar deita de lado**: a areia se acomoda nas laterais e o filete para;
  a janela troca largura e altura. Retomar levanta para o mesmo lado. Scroll
  com ela deitada levanta já virando para o outro lado e retoma com o tempo
  invertido.
- **Presença**: sempre no topo, mas some quando outro app está em tela cheia
  e volta depois. Posição e tamanho são lembrados.
- **Fechar e reabrir**: restaura como fechou — mesma fase, tempo restante,
  blocos, posição, tamanho e configurações — deitada, esperando retomar.
  O tempo não conta com o app fechado nem durante suspensão/hibernação.
- **Configurações** (só aparecem pelo menu): durações das fases, blocos até
  a pausa longa, volume, mudo, sempre no topo e iniciar com o Windows
  (desligado por padrão). O reservatório comporta a maior duração
  configurada; as fases usam a fração proporcional.

## Som

Sons sintetizados proceduralmente em código, sem assets de terceiros:

- Sino de latão suave no fim da fase: 1 toque no fim do foco, 2 no fim da
  pausa. Sem alarme repetindo.
- Areia tombando ao virar; madeira ao pousar.
- Volume e mudo nas configurações.
- Notificação discreta do Windows só se ela estiver escondida por um app em
  tela cheia quando a fase terminar.

## Visual e desempenho

Placas quadradas de madeira média/escura com veio, quatro hastes de
metal preto fosco nos cantos com porcas e pés, bulbos de vidro claro
em gota e areia preta fina (referência: foto enviada pelo Matheus em
2026-12-21). O reservatório aparece como janelinha discreta na face
frontal da placa, com o nível da areia excedente visível. Iluminação fixa suave, tipo janela, com
sombra de contato discreta. Geometria procedural, materiais PBR
simplificados, vidro com fresnel e reflexo, areia híbrida (superfícies
deformáveis com funil e monte com cratera + 8192 partículas em GPU).
Qualidade ultra sempre; parada ou pausada, ela não renderiza à toa.

## Tecnologia e entrega

Rust + winit (janela) + wgpu/WGSL (GPU). Licença MIT. Entrega nas releases
do GitHub: instalador oficial (atalho no menu Iniciar, desinstalador limpo,
iniciar com o Windows desligado por padrão) e executável portátil.
