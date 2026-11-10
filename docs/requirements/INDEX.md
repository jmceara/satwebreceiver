# Requisitos — índice

O que o sistema deve fazer, por área. São a referência funcional das tarefas: uma tarefa cita o
arquivo da sua área e não precisa de material externo ao repositório. Requisito só muda por decisão
do responsável pelo projeto, registrada no próprio arquivo.

| Documento | Área | Consultar quando |
|---|---|---|
| [platforms.md](platforms.md) | Plataformas, perfis de hardware, degradação | Inicialização, desempenho, Fases 1 e 13 |
| [sdr-hal.md](sdr-hal.md) | Receptores SDR e camada de abstração | Fase 4 |
| [signal-processing.md](signal-processing.md) | Motor DSP e processamento reproduzível | Fases 5 e 6 |
| [plugins-satellites.md](plugins-satellites.md) | Plugins, protocolos e perfis de satélite | Fases 7 e 8 |
| [goes-hrit.md](goes-hrit.md) | Primeiro pipeline completo: GOES-R HRIT | Fase 8 |
| [web-interface.md](web-interface.md) | Interface web: princípios e módulos | Fase 2 e toda tela nova |
| [dashboard.md](dashboard.md) | Informações do dashboard e monitoramento | Fases 2 e 3 |
| [spectrum-waterfall.md](spectrum-waterfall.md) | Analisador de espectro e waterfall | Fase 5 |
| [antenna.md](antenna.md) | Ferramentas de antena e alinhamento | Fase 11 |
| [image-manager.md](image-manager.md) | Gerenciador, visualizador e melhoria de imagens | Fases 9 e 10 |
| [configuration.md](configuration.md) | Arquivo JSON de configuração | Fase 3 |
| [logging.md](logging.md) | Logs e diagnóstico | Fases 1 e 3 |
| [backup.md](backup.md) | Backup, recuperação e retenção | Fase 3 |
| [future.md](future.md) | Funcionalidades futuras (não implementar antecipadamente) | Ao avaliar se a arquitetura comporta uma extensão |

Relações: organização em [../architecture/](../architecture/INDEX.md); sequência em
[../development/roadmap.md](../development/roadmap.md); segurança em
[../security/baseline.md](../security/baseline.md).
