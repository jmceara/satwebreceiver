# Criando uma recepção

> Esta página descreve o **modo avançado** (ligue *Modo avançado* em **Configuração → Geral**). A maioria dos operadores só precisa da
> configuração simples: escolher o receptor, o satélite e a pasta dos produtos em **Configuração → Recepção**
> ([goes-hrit-reception.md](goes-hrit-reception.md#2-set-up-the-reception), em inglês).

Uma **recepção** é uma cadeia de processamento (o pipeline de um plugin) alimentada por uma fonte, para um
satélite. Você cria recepções na página **Configuração**, seção **Pipelines**, com listas e chaves: nunca é
preciso digitar JSON nem qualquer outro código. Versão em inglês: [creating-a-reception.md](creating-a-reception.md).

## Antes de começar

- **Uma fonte.** Um receptor que você configurou (veja [sdr-configuration.md](sdr-configuration.md)) ou um
  arquivo IQ bruto declarado para reprodução (Configuração, seção *SDR*, *Arquivos de reprodução*; veja
  [iq-recording.md](iq-recording.md#playing-a-recording-back)). Só aparecem receptores configurados e arquivos
  declarados.
- **Um perfil de satélite**, se quiser um ([satellite-manager.md](satellite-manager.md)). É opcional.

## Criar uma

1. Abra o **Gerenciador de Pipelines** e pressione **Nova recepção**. A seção *Pipelines* da página
   Configuração apenas aponta para lá.
2. **Nome.** Letras minúsculas, dígitos e hífens. Identifica a recepção no Gerenciador de Pipelines e deve ser
   diferente do nome das outras.
3. **Plugin.** O decodificador de protocolo, por exemplo *GOES-R HRIT*. Um plugin que não pode funcionar
   aparece com seu estado e não pode ser escolhido.
4. **Pipeline.** Uma das cadeias de processamento que o plugin oferece. A lista aparece depois que você escolhe
   o plugin.
5. **Fonte.** Um receptor configurado (com seu estado: *livre*, *em uso*, *erro*, *não detectado*) ou um arquivo
   de reprodução.
6. **Satélite.** Só aparecem os satélites que o plugin suporta. Escolha *nenhum* se a recepção não atende a um
   satélite em particular.
7. **Iniciar com o aplicativo.** Ligue para iniciar a recepção quando a estação iniciar.
   **Iniciar e parar com as passagens do satélite** é a alternativa para um satélite que não é
   geoestacionário (Meteor-M): a estação inicia a recepção o número escolhido de segundos antes de cada
   passagem prevista e a para o número escolhido de segundos depois dela. Requer um satélite, a localização
   da estação e elementos orbitais recentes ([página Órbita](antenna-alignment.md#orbit-page)); sem eles nenhuma
   passagem é iniciada e o [log](logs.md) informa o motivo.
8. **Parâmetros.** Cada estágio do pipeline mostra os parâmetros que aceita, com unidade, faixa e se a mudança
   vale ao vivo ou exige reinicialização. O padrão já está em vigor: mude só o que precisar. *Restaurar padrão*
   devolve um parâmetro ao padrão; um valor igual ao padrão não é guardado. Um estágio que o aplicativo não
   consegue descrever avisa isso e mantém seus padrões.
9. Pressione **Concluído** e depois **Salvar**. Alterar recepções afeta a recepção, então você precisa confirmar.

Trocar o plugin limpa o pipeline, o satélite e os parâmetros, porque pertencem ao plugin que você substituiu.

## Depois de salvar

As recepções são lidas quando a estação inicia, então uma recepção salva **vale após a próxima reinicialização**
(a página Configuração avisa quando há uma pendente). Depois de reiniciar, ela aparece no
[Gerenciador de Pipelines](pipeline-manager.md), onde você a inicia.

Uma recepção só inicia com a fonte conectada e configurada: conecte e configure o receptor (ou o arquivo de
reprodução) na página SDR antes. Caso contrário, o Gerenciador de Pipelines mostra a instância no estado *Error*
com o motivo *a fonte não está conectada e configurada*. Um receptor alimenta uma recepção por vez.

## Editar, duplicar e remover

- **Editar**: escolha a recepção no Gerenciador de Pipelines e abra **Configurações**
  ([pipeline-manager.md](pipeline-manager.md#changing-the-settings)). Uma recepção em execução continua como
  estava e fica marcada **Reinício necessário**; pressione **Reiniciar** para usar o que salvou. O nome não pode
  ser trocado: renomear é remover e adicionar outra.
- **Duplicar** cria uma cópia com um nome livre (`nome-copy`) que não inicia com o aplicativo, pois compartilha a
  fonte do original. Escolha outra fonte antes de usar as duas.
- **Remover** pede confirmação. Uma recepção em execução ou iniciando não pode ser removida: pare-a antes no
  Gerenciador de Pipelines. Os produtos já recebidos não são apagados.

Se uma opção ficar marcada, corrija-a: a página coloca cada problema encontrado pela estação no controle que o
causou.
