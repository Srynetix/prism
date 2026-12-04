# Prism's words in other languages

The English text in the code is the key (`i18n.svelte.ts`):

```ts
t('Merge requests')
t('Move {ticket} to “{status}”', { ticket: f.ticket, status: f.status })
tn(n, '{n} review waiting', '{n} reviews waiting')   // each form its own key
tc('state', 'Open')                                     // key `state|Open`, falls back to `Open`
```

Each language has a folder (`fr/`) of dictionaries, one file per part of the app, each a default
export `{ 'English text': 'translation' } satisfies Dictionary`. A key the dictionary lacks shows
in English. A language's dictionaries are one chunk (`fr-all.ts`), read before the app's modules
(`loadLanguage`, in `main.ts` and `remote/main.ts`): a window in English never loads them, and a
word asked before that (a constant of a module the entry imports itself) stays in English, which
the dev build warns about once in the console. The help guides are translated whole: `help/<lang>/NN-id.md`, the same header with
`group` kept in English (Help shows it translated); a block's guide gives `guide.translations`.

A module brings its words in its `defs.js` (`words`, by language), and its back end's messages with
`Block::messages` (`sdk::tr!`); Prism's own translations win over theirs.

What stays in English: config keys and values, ids, what is compared in code (tracker statuses,
saved names), the prompts sent to agents (they follow `[agents] prompt_language`), logs, tests.

## Words for the same thing, in both languages

- **Open** (*Ouvrir*) shows an object of Prism (a drawer, a view): « Open the MR », « Open the agent »;
  **Open in {tool}** (*Ouvrir dans {outil}*) leaves Prism; **Show / Hide** (*Afficher / Masquer*)
  reveals in place. Never See, View or Preview for these.
- A command that asks for more before acting ends with « … » (`New ticket…`, `New agent…`); one
  that acts at once does not.
- A two-click action arms to **Click again to confirm** (*Cliquer pour confirmer*), on the phone
  **Tap again to confirm** (*Toucher pour confirmer*): the action itself goes in the button's title.
  When the second click does more than its label says (Close stops a running agent too), the armed
  label says so: « Tap again to stop and close », or the action's own question (« Merge? »).
- A workstream is a **chantier**; « worktree » stays for the technical detail.

## French

- **Vous**, never tu, except in what is addressed to an agent (prompts, quick answers, prompt
  placeholders) or to the companion pet, which says tu. Actions in the infinitive (`Ouvrir`, `Relancer le pipeline`), states as
  adjectives or past participles (`Ouverte`, `Mergée`).
- Typography: `«  »` for quotes (with no-break spaces inside), a no-break space (U+00A0) before
  `:` `;` `?` `!` `»` and after `«`; `…` for the ellipsis; capital only at the start of a label.
- Units and numbers: `5 min`, `2 h`, `3 j` (jours), `Mo`, `Go`.

| English | Français |
| --- | --- |
| merge request, MR | merge request (f.), MR (f.) — « la MR », « les MR » (no s) |
| pull request, PR | pull request (f.), PR (f.) |
| pipeline, job, stage | pipeline (m.), job (m.), stage (m.) |
| branch, commit, tag, rebase, merge | branche, commit, tag, rebase, merge (« rebaser », « merger ») |
| auto-merge, merge queue | auto-merge, file de merge |
| draft | brouillon |
| review, reviewer, approve | revue, relecteur, approuver |
| worktree | worktree (m.) |
| ticket, sprint, board | ticket, sprint, tableau |
| assignee, assign | assigné, assigner |
| estimate | estimation |
| agent, prompt, plan mode | agent, prompt, mode plan |
| permission (an agent asks) | autorisation |
| waits for you / your turn | vous attend / à vous |
| session | session |
| block, page, rail | bloc, page, rail |
| Settings | Réglages |
| Alerts, For me | Alertes, Pour moi |
| pod, cluster, namespace, deployment | pod, cluster, namespace, déploiement |
| release, deploy, rollout | release, déployer, déploiement |
| vulnerability | vulnérabilité |
| note, tag | note, étiquette |
| shell, terminal | shell, terminal |
| phone, remote | téléphone, accès à distance |
| pack, profile | pack, profil |
| theme, density | thème, densité |
| on / off | activé / désactivé |
| loading… | chargement… |
| retry | relancer |
| logs | logs |
| refinement, refine | affinage, affiner |
| CLI | CLI (f.) — « la CLI » |
| repository, repo | dépôt |
| label | étiquette |
| thread (of an MR) | discussion |
| blocker | bloqueur |
| artifact | artefact |
| quick action | action rapide |
| passkey, skill | passkey, skill |
| pull, push | tirer, pousser |
| usage (CPU, memory, plan) | utilisation |
| plan (a CLI's subscription) | forfait |
| Day trail, Digest | Fil du jour, Résumé |
| exit code | code de sortie |
| scan (Disk usage), scan (vulnerabilities) | scanner, analyse (« Réanalyser », `vulns\|Rescan`) |
| Esc, Enter | Échap, Entrée |
| EPIC | EPIC (m.) — « un EPIC » |
| Trash | Corbeille |
| prefilled | prérempli |

« Répondre » has no passive: never « une question répondue », write « une fois la réponse donnée ».
A key used in two places with two meanings is split with `tc` (`tc('console', 'closed')`): the
dictionaries are merged into one, so the same key translated twice keeps only one translation.
