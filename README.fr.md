# Neuralwatt Companion

[English](README.md)

Une app pour la barre de menus de macOS qui montre si vous consommez trop vite votre quota mensuel [Neuralwatt](https://neuralwatt.com).

> App non officielle, sans lien avec Neuralwatt et sans son approbation.

![L'app en mode clair et en mode sombre](docs/screenshot-fr.png)

## Ce qu'elle affiche

- **Dans la barre de menus :** la part du quota mensuel déjà consommée, avec un ▲ quand vous êtes en avance sur le calendrier.
- **Quota du mois :** une jauge avec une case par jour et un repère pour aujourd'hui, la date à laquelle le quota serait épuisé et ce que vous pouvez consommer par jour pour tenir jusqu'à la recharge.
- **Énergie gratuite du jour :** ce qu'il reste, l'heure de recharge et les modèles couverts.

L'interface est en français ou en anglais, selon la langue de votre Mac.

## Installation

Il faut macOS 14.5 ou plus récent.

### Télécharger l'app

1. Récupérez le `.dmg` de la [dernière version](../../releases/latest) et glissez l'app dans Applications.
2. Ouvrez-la. macOS la bloque la première fois, car elle n'est pas notarisée par Apple.
3. Allez dans **Réglages Système > Confidentialité et sécurité**, descendez et cliquez sur **Ouvrir quand même**.

Il faudra peut-être recommencer après une mise à jour. Pour l'éviter, compilez l'app vous-même : macOS ne bloque pas les apps compilées sur votre propre Mac.

Pour vérifier que le `.dmg` a bien été compilé par GitHub Actions depuis ce dépôt, utilisez [GitHub CLI](https://cli.github.com) :

```bash
gh attestation verify chemin/vers/le-fichier.dmg --repo Antonin06/neuralwatt-companion
```

### Mises à jour

Quand une nouvelle version sort, l'app l'affiche avec un bouton **Mettre à jour**. Rien n'est téléchargé ni installé avant votre clic. L'app n'accepte que les mises à jour signées avec la clé de ce projet. Vous pouvez aussi lancer une recherche depuis les réglages.

### La compiler soi-même

Il faut [Rust](https://rustup.rs) 1.92 ou plus récent, [Node.js](https://nodejs.org) 20 ou plus récent et les outils de ligne de commande Xcode (`xcode-select --install`). Clonez ce dépôt, puis lancez :

```bash
npm ci
npm run build
cp -R "src-tauri/target/release/bundle/macos/Neuralwatt Companion.app" /Applications/
```

## Configuration

Cliquez sur l'icône de la barre de menus, ouvrez les réglages et collez une clé API créée sur le [portail Neuralwatt](https://portal.neuralwatt.com). Les réglages affichent ensuite le nom de la clé utilisée.

## Confidentialité

- Votre clé API est conservée dans le trousseau macOS, jamais dans un fichier. L'app y accède avec l'outil `security` d'Apple, pour que macOS ne demande pas votre mot de passe après chaque mise à jour. En contrepartie, les autres programmes lancés sous votre session peuvent aussi la lire avec cet outil.
- L'app lit votre quota sur `api.neuralwatt.com`, une fois par minute et quand vous l'ouvrez. Elle n'envoie aucun prompt et ne contient aucun outil de mesure d'audience.
- Elle demande aussi à GitHub si une nouvelle version existe, à son lancement puis une fois par jour. Comme tout site que vous visitez, GitHub voit votre adresse IP. Votre clé et votre consommation ne lui sont jamais envoyées.

## Calcul du rythme

L'app compare la part du quota consommée à la part du cycle écoulée, puis convertit l'écart en jours. En dessous d'un jour, vous êtes dans le rythme. La projection prolonge votre consommation moyenne depuis le début du cycle, et n'apparaît qu'après deux jours.

Sur les abonnements annuels et pendant un essai, Neuralwatt recharge le quota tous les 30 jours. L'app compte ces cycles à partir du début de la période de facturation en cours.

## Développement

```bash
npm run dev    # lancer l'app
npm test       # lancer les tests
```

Pour publier une version, modifiez son numéro dans `src-tauri/Cargo.toml`, puis poussez un tag identique, par exemple `v0.1.0`. GitHub Actions compile le `.dmg` et la mise à jour signée, puis crée une version en brouillon. Les apps installées la proposent une fois ce brouillon publié.

Les mises à jour sont signées avec une clé privée conservée dans l'environnement `release` du dépôt (`TAURI_SIGNING_PRIVATE_KEY` et `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`). Gardez-en une copie hors ligne : sans elle, les apps installées ne peuvent plus être mises à jour.

## Licence

[MIT](LICENSE)
