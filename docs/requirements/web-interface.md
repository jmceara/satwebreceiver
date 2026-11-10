# Requisitos — interface web

## Princípio

O sistema é operado exclusivamente pela interface web. Operações rotineiras não exigem acesso local
ao computador. A interface permite controlar todas as funcionalidades disponíveis.

## Referência visual

A interface preserva a identidade visual e os padrões de usabilidade do projeto `gerencia_eventos`,
adaptados ao sistema meteorológico, sem copiar funcionalidades ou regras de negócio alheias. Análise
e padrões: [../frontend/INDEX.md](../frontend/INDEX.md).

## Características

Moderna, responsiva, intuitiva, profissional, organizada, consistente, adequada a operação
prolongada e compatível com diferentes resoluções.

## Módulos obrigatórios

1. Dashboard · 2. SDR Manager · 3. Spectrum Analyzer · 4. Waterfall · 5. Antenna Alignment ·
6. Satellite Manager · 7. Plugin Manager · 8. Pipeline Manager · 9. Image Gallery · 10. Image
Viewer · 11. Image Enhancement · 12. Reception History · 13. System Monitor · 14. Logs ·
15. Configuration · 16. Administration.

Posição no menu e estado de cada um: [../frontend/navigation.md](../frontend/navigation.md).

## Disponibilidade progressiva

- A interface começa nos primeiros lotes e evolui junto com o backend; não aguarda os decodificadores.
- Cada módulo aparece assim que possui implementação funcional.
- Não criar telas que simulem funcionalidades inexistentes.
- Módulo ainda não implementado apresenta claramente seu estado.
- Estados padronizados: Available, Running, Stopped, Initializing, Warning, Error, Not Implemented,
  Unsupported.
- Dados demonstrativos são identificados como tais.

## Comunicação

REST para consultas e comandos; WebSocket para tempo real; JSON para configuração e comunicação
estruturada. Segurança: [../security/baseline.md](../security/baseline.md).
