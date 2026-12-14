---
name: Patrimônio
version: '1.0'
description: Painel de finanças pessoais com resumo patrimonial, carteira e transações.
locale: pt-BR
currency: BRL
themes:
- light
- dark
colors:
  shared:
    hero: '#000000'
    hero-text: '#FFFFFF'
    hero-label: '#D5D5D9'
    hero-cents: '#8A8A90'
    hero-muted: '#AAAAB1'
    hero-divider: '#242425'
    hero-control: '#202023'
    hero-nav: '#ABABAF'
    hero-gain: '#43DCA3'
    brand: '#696BFF'
    avatar: '#DDDFFF'
    avatar-text: '#25236D'
    chart-line: '#7676FF'
    chart-top: '#585AFF'
    chart-bottom: '#494FDF'
    chart-point: '#898AFF'
    chart-halo: '#686AFF55'
    chart-grid: '#36363B'
    chart-axis: '#99999F'
  light:
    canvas: '#FFFFFF'
    ink: '#101012'
    secondary: '#71717A'
    divider: '#ECECEF'
    row-hover: '#FAFAFA'
    control: '#F2F2F4'
    action: '#000000'
    action-text: '#FFFFFF'
    positive: '#008759'
    negative: '#D53549'
    spark-up: '#00AA78'
    spark-down: '#EF4557'
    dialog: '#FFFFFF'
    dialog-copy: '#525258'
    dialog-rule: '#EEEEEE'
    close: '#EEEEEE'
    close-icon: '#000000'
    backdrop: '#00000099'
    field: '#FFFFFF'
    field-border: '#DDDDDD'
    footer: '#73737A'
  dark:
    canvas: '#101113'
    ink: '#F6F7FA'
    secondary: '#ADAFB9'
    divider: '#2B2C32'
    row-hover: '#1B1C20'
    control: '#27282E'
    action: '#F6F7FA'
    action-text: '#101113'
    positive: '#43DCA3'
    negative: '#FF7687'
    spark-up: '#43DCA3'
    spark-down: '#FF7687'
    dialog: '#1B1C20'
    dialog-copy: '#ADAFB9'
    dialog-rule: '#2B2C32'
    close: '#27282E'
    close-icon: '#F6F7FA'
    backdrop: '#000000BB'
    field: '#101113'
    field-border: '#41424A'
    footer: '#ADAFB9'
    focus: '#999BFF'
    placeholder: '#ADAFB9'
typography:
  family: Inter, Arial, sans-serif
  weights: 100 900
  body: 16px
  balance: clamp(40px, 4.84vw, 69px)
  balance-mobile: clamp(32px, 10vw, 55px)
  section: clamp(24px, 2.2vw, 32px)
rounded:
  field: 12px
  dialog: 24px
  pill: 99px
  circle: 50%
breakpoints:
  compact: 1000px
  mobile: 800px
  narrow: 380px
motion:
  button: 180ms ease
---

# Patrimônio · Guia de design

O primeiro olhar vai para o patrimônio em reais. O segundo acompanha a curva de evolução. Abaixo, duas listas respondem a perguntas diferentes. **Minha carteira** mostra onde o dinheiro está investido. **Últimas transações** mostra o que entrou e saiu.

O topo preto ocupa toda a largura nos dois temas. A mudança de fundo logo abaixo do gráfico separa o resumo das listas. Use espaço, alinhamento e divisórias finas para organizar o conteúdo. Evite sombras e cartões em volta de cada bloco.

## 1. Temas e cores

O bloco YAML acima contém os valores de referência. Combine os tokens de `shared` com os de `light` ou `dark`. Os nomes descrevem a função de cada cor e podem ser usados como variáveis CSS. O exemplo no fim do documento faz essa conversão.

| Uso | Claro | Escuro |
| --- | --- | --- |
| Fundo das listas · `canvas` | `#FFFFFF` | `#101113` |
| Texto principal · `ink` | `#101012` | `#F6F7FA` |
| Metadados · `secondary` | `#71717A` | `#ADAFB9` |
| Divisória de linha · `divider` | `#ECECEF` | `#2B2C32` |
| Linha sob o ponteiro · `row-hover` | `#FAFAFA` | `#1B1C20` |
| Botão secundário · `control` | `#F2F2F4` | `#27282E` |
| Salvar e filtro ativo · `action` | `#000000` | `#F6F7FA` |
| Texto sobre a ação ativa · `action-text` | `#FFFFFF` | `#101113` |
| Entrada ou alta · `positive` | `#008759` | `#43DCA3` |
| Variação negativa · `negative` | `#D53549` | `#FF7687` |
| Minigráfico de alta · `spark-up` | `#00AA78` | `#43DCA3` |
| Minigráfico de baixa · `spark-down` | `#EF4557` | `#FF7687` |
| Fundo do diálogo · `dialog` | `#FFFFFF` | `#1B1C20` |
| Texto do diálogo · `dialog-copy` | `#525258` | `#ADAFB9` |
| Divisória do diálogo · `dialog-rule` | `#EEEEEE` | `#2B2C32` |
| Botão de fechar · `close` | `#EEEEEE` | `#27282E` |
| Ícone de fechar · `close-icon` | `#000000` | `#F6F7FA` |
| Sobreposição do diálogo · `backdrop` | `#00000099` | `#000000BB` |
| Fundo do campo · `field` | `#FFFFFF` | `#101113` |
| Borda do campo · `field-border` | `#DDDDDD` | `#41424A` |
| Rodapé · `footer` | `#73737A` | `#ADAFB9` |

O símbolo do Patrimônio usa violeta `#696BFF`. O gráfico usa uma linha mais clara, `#7676FF`, para se destacar no preto. O cobalto `#494FDF` aparece na base do gradiente. Reserve o branco para a ação principal do topo. Preserve as cores próprias dos logotipos de empresas em ambos os temas.

### Troca de tema

- Aplique `data-theme="light"` ou `data-theme="dark"` no elemento `html` antes da primeira pintura.
- Leia a preferência salva em `patrimonio-theme`. Sem escolha manual, acompanhe `prefers-color-scheme: dark`, inclusive se o sistema mudar com a página aberta.
- Mostre a lua no modo claro e o sol no escuro. O botão fica antes do sino, tem ícone de 22 px, nome acessível “Modo escuro” e `aria-pressed` verdadeiro quando ativo.
- Ao alternar, salve a escolha em `localStorage`. Mantenha a aba, o período e os valores ocultos ou visíveis como estavam.
- No escuro, use foco de 2 px em `#999BFF`, afastado 2 px, e texto de exemplo em `#ADAFB9`. No claro, preserve o foco e o texto de exemplo nativos.

## 2. Tipografia e números

Carregue Inter variável em WOFF2, com pesos de 100 a 900 e alternativas Arial e sans-serif. A forma compacta dos títulos contrasta com o espaçamento natural das descrições.

| Elemento | Tamanho em tela ampla | Peso | Ajuste |
| --- | --- | --- | --- |
| Marca Patrimônio | 29 px | 680 | Espaçamento −1,5 px |
| Navegação | 15 px | 510 | Rótulos em caixa normal |
| Patrimônio total | 20 px | 400 | Espaçamento −0,5 px |
| Valor principal | `clamp(40px, 4.84vw, 69px)` | 520 | Entrelinha 1,1 e espaçamento −0,06 em |
| Variação do período | 16 px | 510 | Complemento em 14 px e peso 400 |
| Nova transação | 16 px | 565 | Ícone de adição de 20 px |
| Título de seção | `clamp(24px, 2.2vw, 32px)` | 570 | Espaçamento −0,05 em |
| Nome e valor da linha | 16 px | 600 | Espaçamento −0,4 px |
| Descrição e data | 14 px | 420 | Margem superior de 5 px |
| Filtros e períodos | 14 px | 510 | Centralizados |
| Datas do gráfico | 13 px | 400 | Distribuídas no eixo horizontal |

Formate com `Intl.NumberFormat('pt-BR', { style: 'currency', currency: 'BRL' })`. No resumo, mantenha **R$ 128.450** em branco e **,32** em cinza `#8A8A90` na mesma linha e no mesmo tamanho. Alinhe à direita os valores das listas.

Use o sinal junto da cor. Uma entrada aparece como **+ R$ 1.500,00** em verde. Uma despesa aparece como **− R$ 21,90** na cor principal do texto. Reserve o vermelho para quedas de ativos, como **−1,08%**. O botão de olho substitui os valores monetários por `R$ •••••`.

## 3. Composição em telas amplas

Centralize o conteúdo em `min(87%, 1220px)`. Os fundos do topo e da área inferior vão de borda a borda. Alinhe a marca, o patrimônio e a primeira lista pela mesma margem esquerda.

| Região | Construção |
| --- | --- |
| Barra superior | 88 px de altura, divisória de 1 px em `#242425`. Marca à esquerda, navegação no centro, tema, sino e avatar à direita. |
| Resumo | Grade de 45% e 55%, alinhamento vertical central, 58 px acima e 62 px abaixo. |
| Coluna do saldo | Rótulo e olho separados por 12 px. Valor com margens verticais de 16 px. Ações 43 px abaixo da variação. |
| Coluna do gráfico | Períodos à direita, gráfico de 198 px de altura com margens de 25 px acima e 8 px nas laterais. Eixo 12 px abaixo. |
| Listas | Grade `1.14fr 1fr`, intervalo de 7% e 48 px de respiro vertical. Título e atalho na mesma linha, 15 px antes da lista. |
| Página de uma lista | Coluna central de até 820 px. Linhas com altura mínima de 79 px. |
| Rodapé | Texto de 14 px alinhado à margem, 32 px de espaço inferior. Identifique dados fictícios na demonstração. |

Em **Visão geral**, mostre quatro ativos e quatro lançamentos. Em **Investimentos**, o resumo passa a exibir “Total investido” e a carteira completa. Em **Transações**, exiba “Saldo disponível” e os filtros “Todas”, “Entradas” e “Saídas”.

## 4. Componentes

### Navegação e ações

- Desenhe o símbolo com três faixas inclinadas de largura decrescente em uma área de 34 × 33 px. Deixe 8 px até o nome Patrimônio.
- Use botões em cápsula com raio de 99 px. Na barra, a aba ativa tem fundo `#202023` e texto branco. As demais usam texto `#ABABAF`. Altura de 41 px e preenchimento horizontal de 19 px.
- Agrupe controles circulares de 44 px com intervalo de 14 px. O avatar usa iniciais em `#25236D` sobre `#DDDFFF`.
- “Nova transação” é uma cápsula branca de 49 px com texto preto, 23 px de preenchimento lateral e 9 px entre ícone e texto. Separe o botão circular de mais opções, também de 49 px, por 12 px.
- “Ver carteira”, “Ver todas” e “Voltar” usam o fundo `control`, altura de 36 px e 16 px nas laterais. Ao passar o ponteiro, os botões passam a 75% de opacidade em 180 ms. As linhas clicáveis mantêm opacidade total e trocam de fundo.

### Carteira e transações

Cada linha é um botão de largura total, com cantos retos, altura mínima de 84 px e intervalo interno de 12 px. Separe as linhas por um traço de 1 px e remova o último. Use logotipo circular de 46 px.

| Lista | Esquerda | Centro | Direita |
| --- | --- | --- | --- |
| Carteira | Logotipo, código e nome da empresa | Minigráfico de 23% da largura, até 116 px | Posição e variação diária em 30% da linha |
| Transações | Logotipo, descrição e categoria | Espaço flexível | Valor com sinal e data |

Ao selecionar um ativo, abra os detalhes de quantidade, posição e variação diária. Ao selecionar um lançamento, exiba descrição, categoria, valor e data. Permita excluir os lançamentos adicionados pelo usuário na demonstração.

### Gráficos

- Use os períodos **1D, 1S, 1M, 6M, 1A e Tudo**. Inicie em **6M**. Cada opção tem altura de 34 px, 15 px nas laterais e 5 px até a próxima. A opção ativa segue a navegação superior.
- No SVG principal, use `viewBox="0 0 640 200"`. Desenhe quatro guias horizontais em `#36363B` com padrão `3 5`. A curva tem 3 px de espessura constante e junções arredondadas.
- Preencha até a base com gradiente vertical de `#585AFF` a 52% até `#494FDF` a 1%. Marque o último ponto com círculo de raio 5 em `#898AFF` e halo de raio 13 em `#686AFF55`.
- Ao mover o ponteiro, mostre uma guia vertical branca tracejada e o valor em caixa branca com texto preto de 14 px, raio de 12 px e preenchimento de 9 × 13 px. Respeite a ocultação de valores.
- Nos minigráficos, use `viewBox="0 0 110 36"`, linha de 1,8 px e os tokens `spark-up` e `spark-down`. Dispense eixos e preenchimento. A variação numérica continua visível.

### Diálogos e formulário

Centralize o diálogo com largura `min(440px, 94%)`, raio de 24 px e preenchimento de 30 px. Posicione o botão circular de fechar de 35 px à direita do título. Os detalhes usam pares de rótulo e valor com 15 px de espaço vertical e valor alinhado à direita.

Em “Nova transação”, organize tipo, descrição, valor em reais e categoria em uma coluna. Campos com largura total, borda de 1 px, raio de 12 px e preenchimento de 14 px. Deixe 7 px após o rótulo de 14 px e 18 px até o próximo. O botão “Salvar transação” ocupa a largura útil e usa `action` e `action-text`.

## 5. Adaptação a telas menores

As regras abaixo se acumulam à medida que a tela diminui.

| Largura | Mudanças |
| --- | --- |
| Até 1000 px | Contêiner de 92%, resumo em 46% e 54%, listas separadas por 4%, minigráficos com 18%. Variação em 14 px. |
| Até 800 px | Contêiner de 89%. Marca de 25 px e controles de 38 px na primeira linha. Navegação de 14 px na segunda. Empilhe saldo, gráfico, carteira e transações. |
| Até 800 px | Valor em `clamp(32px, 10vw, 55px)`, rótulo em 18 px, gráfico de 155 px e datas de 12 px. Distribua os períodos pela largura. |
| Até 800 px | Resumo e listas com 32 px de espaço vertical. Separe seções por 38 px. Na visão geral, linhas de pelo menos 76 px, logotipos de 40 px, nomes de 15 px e descrições de 13 px. |
| Até 380 px | Oculte os minigráficos, preserve os percentuais. Reduza a navegação para 13 px com 6 px laterais e o complemento da variação para 12 px. |

## 6. Variáveis CSS para reutilização

O trecho abaixo organiza as cores da interface em propriedades reutilizáveis. Aplique as variáveis compartilhadas ao topo e as variáveis temáticas ao conteúdo inferior. A classe de exemplo `.row` representa uma linha clicável.

```css
:root {
  --hero: #000000;
  --hero-text: #FFFFFF;
  --hero-label: #D5D5D9;
  --hero-cents: #8A8A90;
  --hero-muted: #AAAAB1;
  --hero-divider: #242425;
  --hero-control: #202023;
  --hero-nav: #ABABAF;
  --hero-gain: #43DCA3;
  --brand: #696BFF;
  --avatar: #DDDFFF;
  --avatar-text: #25236D;
  --chart-line: #7676FF;
  --chart-top: #585AFF;
  --chart-bottom: #494FDF;
  --chart-point: #898AFF;
  --chart-halo: #686AFF55;
  --chart-grid: #36363B;
  --chart-axis: #99999F;
}

:root, [data-theme="light"] {
  color-scheme: light;
  --canvas: #FFFFFF;
  --ink: #101012;
  --secondary: #71717A;
  --divider: #ECECEF;
  --row-hover: #FAFAFA;
  --control: #F2F2F4;
  --action: #000000;
  --action-text: #FFFFFF;
  --positive: #008759;
  --negative: #D53549;
  --spark-up: #00AA78;
  --spark-down: #EF4557;
  --dialog: #FFFFFF;
  --dialog-copy: #525258;
  --dialog-rule: #EEEEEE;
  --close: #EEEEEE;
  --close-icon: #000000;
  --backdrop: #00000099;
  --field: #FFFFFF;
  --field-border: #DDDDDD;
  --footer: #73737A;
}

[data-theme="dark"] {
  color-scheme: dark;
  --canvas: #101113;
  --ink: #F6F7FA;
  --secondary: #ADAFB9;
  --divider: #2B2C32;
  --row-hover: #1B1C20;
  --control: #27282E;
  --action: #F6F7FA;
  --action-text: #101113;
  --positive: #43DCA3;
  --negative: #FF7687;
  --spark-up: #43DCA3;
  --spark-down: #FF7687;
  --dialog: #1B1C20;
  --dialog-copy: #ADAFB9;
  --dialog-rule: #2B2C32;
  --close: #27282E;
  --close-icon: #F6F7FA;
  --backdrop: #000000BB;
  --field: #101113;
  --field-border: #41424A;
  --footer: #ADAFB9;
  --focus: #999BFF;
  --placeholder: #ADAFB9;
}

.hero { background: var(--hero); color: var(--hero-text); }
body { background: var(--canvas); color: var(--ink); }
.row { border-bottom: 1px solid var(--divider); }
.row:last-child { border-bottom: 0; }
.row:hover { background: var(--row-hover); }
.row small { color: var(--secondary); }
.row .up { color: var(--positive); }
.row .down { color: var(--negative); }
[data-theme="dark"] :focus-visible {
  outline: 2px solid var(--focus);
  outline-offset: 2px;
}
```

## 7. Revisão de novas telas

- [ ] O topo continua preto ao alternar o tema e o valor principal permanece legível.
- [ ] A escolha de tema persiste após recarregar. A troca preserva o período e a aba.
- [ ] As listas diferenciam saída, entrada e desvalorização pelos sinais e pelas cores.
- [ ] O valor oculto continua protegido nos detalhes e na consulta do gráfico.
- [ ] Em 375 px, os valores permanecem alinhados e a navegação fica acessível.
- [ ] O teclado alcança os botões e o foco permanece visível nos dois temas.

