## Für Entwickler

- Ablauf: Auf geschütztem `main` versucht `rust-aufraeumen.yml` nicht mehr, seinen PR selbst zu mergen. Der Lauf endet grün und nennt den PR, den ein Mensch freigibt und mergt. `actions: write` braucht der Job nicht mehr.
