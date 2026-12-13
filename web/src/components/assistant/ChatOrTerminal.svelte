<script lang="ts">
  import { t } from '../../i18n.svelte'
  import { assistantView } from '../../assistant.svelte'

  /**
   * Chat or Terminal, for the conversation shown (the thread's current session, a side thread):
   * its terminal is its CLI's own screen, for what the Chat does not offer (a menu, a choice, a
   * command). The choice holds from one conversation to the next (`assistantView.terminal`).
   */
</script>

<div class="seg" role="group" aria-label={t('Shown as')}>
  <button aria-pressed={!assistantView.terminal} onclick={() => (assistantView.terminal = false)} title={t('Its conversation, its proposals as cards')}>{t('Chat')}</button>
  <button aria-pressed={assistantView.terminal} onclick={() => (assistantView.terminal = true)} title={t('Its CLI’s own screen: menus, choices, commands the Chat does not offer')}>{t('Terminal')}</button>
</div>
