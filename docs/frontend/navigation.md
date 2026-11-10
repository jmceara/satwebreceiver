# Navegação

## Layout

- Menu lateral (rail) fixo à esquerda, 252 px; conteúdo à direita.
- Barra superior fixa com a trilha de navegação; no celular, também o botão que abre o menu.
- Conteúdo: cabeçalho de página (título, subtítulo, ações) seguido de cartões em pilha vertical.
- Abaixo de 880 px o menu vira gaveta sobreposta. Acima, pode ser recolhido para só ícones (escolha
  lembrada no navegador), com o nome do item como dica.

## Menu lateral

De cima para baixo: marca (nome e subtítulo da aplicação) · botão de recolher · itens de topo ·
grupos recolhíveis · rodapé (conta e sair, idioma, alternância claro/escuro, versão).

Regras:

1. Todo item tem ícone e rótulo.
2. A cor vem do grupo e só o ícone a recebe; o texto fica neutro.
3. O grupo da página atual abre sozinho; o item ativo recebe `aria-current="page"`.
4. Item que o usuário não tem permissão de usar não aparece; grupo sem itens visíveis some.
5. O menu é montado a partir de um registro único de itens (rota, rótulo, ícone, grupo, ordem,
   permissão, estado), não de listas espalhadas pelas telas.

## Grupos e módulos

Os 16 módulos obrigatórios e sua posição. A coluna "Estado" reflete a implementação real e é
atualizada pela tarefa que entrega o módulo.

| Grupo | Cor | Módulo | Fase | Estado |
|---|---|---|---|---|
| (topo) | info | Dashboard | 2 | Not Implemented |
| Reception | success | SDR Manager | 4 | Not Implemented |
| Reception | success | Spectrum Analyzer | 5 | Not Implemented |
| Reception | success | Waterfall | 5 | Not Implemented |
| Reception | success | Antenna Alignment | 11 | Not Implemented |
| Reception | success | Reception History | 9 | Not Implemented |
| Processing | attention | Satellite Manager | 7–8 | Not Implemented |
| Processing | attention | Plugin Manager | 7 | Not Implemented |
| Processing | attention | Pipeline Manager | 7 | Not Implemented |
| Images | info | Image Gallery | 9 | Not Implemented |
| Images | info | Image Viewer | 9 | Not Implemented |
| Images | info | Image Enhancement | 10 | Not Implemented |
| System | identity | System Monitor | 3 | Not Implemented |
| System | identity | Logs | 3 | Not Implemented |
| System | identity | Configuration | 3 | Not Implemented |
| System | identity | Administration | 12 | Not Implemented |

Image Viewer e Image Enhancement são alcançados a partir da galeria; podem não ter item próprio no
menu. Sair usa a cor de erro, no rodapé.

## Disponibilidade progressiva

Cada módulo aparece assim que possui implementação funcional. Módulo ainda não implementado pode
aparecer no menu, desde que a tela informe claramente o estado `Not Implemented` (componente de
estado vazio) — nunca uma tela que simule a funcionalidade.

## Estados padronizados

Usados em módulos, dispositivos, pipelines e serviços, na API e na interface, sempre com estes nomes:

| Estado | Significado | Apresentação |
|---|---|---|
| `Available` | Pronto para uso, parado por não ter sido iniciado | Selo info |
| `Running` | Em execução | Selo success |
| `Stopped` | Parado por ação do operador | Selo neutro |
| `Initializing` | Iniciando | Selo attention, com indicador de atividade |
| `Warning` | Funcionando com problema que requer atenção | Selo attention |
| `Error` | Falhou | Selo error |
| `Not Implemented` | Ainda não existe nesta versão | Selo neutro, tracejado |
| `Unsupported` | Não suportado por este hardware ou plataforma | Selo neutro |

O estado é sempre mostrado com o texto, nunca só pela cor. `Warning` e `Error` trazem o motivo.
