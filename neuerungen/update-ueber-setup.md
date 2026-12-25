## Neu

- **Updates über das Setup:** Wurde das Programm in Windows mit dem Setup installiert, bringt ein Update jetzt alles mit, auch neue Menüpunkte und Verknüpfungen, und in den Windows-Einstellungen steht die richtige Version. Ihre Antworten von der ersten Installation gelten weiter. Gefragt wird nur, wenn eine Option neu dazukommt.
- **Für alle Benutzer:** Das Setup fragt beim ersten Mal, ob es nur für Sie oder für alle Benutzer dieses Computers installiert. Für alle braucht es Administratorrechte, auch bei jedem Update.

## New

- **Updates through the setup:** If the program was installed with the setup on Windows, an update now brings everything along, including new menu items and shortcuts, and the Windows settings show the right version. Your answers from the first installation still apply. You are only asked when there is a new option.
- **For all users:** The first time, the setup asks whether to install just for you or for all users of this computer. For all users it needs administrator rights, also for every update.

## Für Entwickler

- `installer/basis.iss` kennt `/UPDATE=1`. Die Update-Funktion startet damit das Setup aus dem Release, wenn das Programm damit installiert wurde, wartet und startet die neue Version. Startet sie nicht, kommt im eigenen Konto die vorige zurück. Einzelne Programmdateien und Versionen mit älterem Setup tauscht sie weiter selbst. Am Programm ist dafür nichts zu ändern.
- Eine neue Option in `[Tasks]` erscheint beim nächsten Update von selbst.
- Mit „für alle“ läuft auch `[Code]` und `[Run]` eines Programms mit Administratorrechten. Wer dort `HKCU` benutzt, nimmt `HKA`. Wer das nicht will, setzt vor dem Einbinden `PrivilegesRequiredOverridesAllowed=commandline`.
