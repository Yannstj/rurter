_default:
    @just --list --unsorted

# Se connecter à sa boîte
login *args:
    cargo run -q -- login {{args}}

# Derniers mails et leur catégorie
list *args:
    cargo run -q -- list {{args}}

# Expéditeurs les plus fréquents
senders *args:
    cargo run -q -- senders {{args}}

# Ce que le tri ferait, sans rien modifier
dry-run *args:
    cargo run -q -- sort --dry-run {{args}}

# Parcourir le plan de tri à l'écran (lecture seule)
tui *args:
    cargo run -q -- tui {{args}}

# Ranger les mails (déplace sans confirmation)
sort *args:
    cargo run -q -- sort {{args}}

# Annuler le dernier tri
undo *args:
    cargo run -q -- undo {{args}}

# Derniers mails déplacés
history *args:
    cargo run -q -- history {{args}}

# Trier en continu
watch *args:
    cargo run -q -- watch {{args}}

# Tests
test:
    cargo test --workspace

# Format, lint et tests, avant de commiter
check:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace

# Formater le code
fmt:
    cargo fmt --all

# Se connecter depuis Docker (une seule fois)
docker-login *args:
    mkdir -p config
    docker compose build
    docker compose run --rm -p 127.0.0.1:8765:8765 rurter login {{args}}

# Lancer le tri en arrière-plan
up:
    mkdir -p config
    docker compose up -d --build --remove-orphans

# Arrêter (session et historique conservés)
down:
    docker compose down --remove-orphans

# Suivre ce que fait le conteneur
logs:
    docker compose logs -f

# Une commande dans le conteneur, ex. `just docker history`
docker +args:
    docker compose run --rm rurter {{args}}
