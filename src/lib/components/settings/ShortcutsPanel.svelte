<script lang="ts">
  import { en } from '../../i18n/en';
</script>

<div class="w-full pb-4">
  <h2 class="text-20 font-bold tracking-tight text-text">{en.settings.shortcuts.title}</h2>

  <table class="mt-4 w-full border-collapse text-13">
    <thead>
      <tr class="text-left text-11 uppercase tracking-[0.04em] text-text-faint">
        <th class="pb-2 font-semibold">{en.settings.shortcuts.columnAction}</th>
        <th class="w-[150px] pb-2 font-semibold">{en.settings.shortcuts.columnKeys}</th>
        <th class="w-[130px] pb-2 font-semibold">{en.settings.shortcuts.columnScope}</th>
      </tr>
    </thead>
    <tbody>
      {#each en.settings.shortcuts.rows as [action, keys, scope] (action + keys)}
        <tr class="border-t border-line">
          <td class="py-2 pr-2 text-text">{action}</td>
          <td class="py-2 pr-2">
            <span class="kbd h-[20px] whitespace-nowrap px-1.5 text-11">{keys}</span>
          </td>
          <td class="py-2 text-12 text-text-dim">{scope}</td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>
