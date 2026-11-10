# Requisitos — funcionalidades futuras

A arquitetura deve **permitir** a inclusão posterior destes itens. Eles **não** são implementados
antecipadamente; cada um entra no roadmap por decisão do responsável pelo projeto.

- GOES GRB, HimawariCast, GK-2A, NOAA HRPT, Meteor LRPT e outros satélites meteorológicos.
- Integração com rotadores de antena; rastreamento automático.
- Alertas configuráveis.
- Processamento geoespacial; sobreposição de mapas.
- Animações temporais; comparação de imagens.
- Produtos meteorológicos derivados.
- Exportação de dados; integração com ferramentas externas.
- API pública para aplicações de terceiros.
- Gerenciamento de múltiplas estações.

Ao projetar um contrato, verificar se ele impede algum destes itens; se impedir, registrar na tarefa
e ajustar o contrato, sem implementar a funcionalidade.
