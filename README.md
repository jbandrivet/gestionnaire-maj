# Gestionnaire de mises à jour

Mises à jour et pilotes au look Ubuntu « Human » de 2008, écrit en Rust (egui).

![Fenêtre principale](docs/fenetre.png)

## Installer

Téléchargez le fichier `.deb` de la [dernière version](https://github.com/jbandrivet/gestionnaire-maj/releases/latest), puis :

    sudo apt install ./gestionnaire-maj_1.5.0_amd64.deb

Puis : menu des applications → **Gestionnaire de mises à jour**.

## Ce qu'il fait

- **Mises à jour** : liste classée (sécurité, recommandées, autres sources,
  progressives, Snap, Flatpak, AppImage), cases à cocher, taille du téléchargement,
  description et liste des modifications de chaque paquet. « Installer les
  mises à jour » demande le mot de passe une fois, puis montre l'avancement.
- **AppImage** : les AppImage rangées dans Téléchargements, Applications,
  AppImages, Bureau, `~/.local/bin` ou lancées depuis un raccourci du menu.
  La nouvelle version est trouvée grâce à l'information de mise à jour écrite
  dans l'AppImage, ou dans une liste de logiciels connus (Arduino IDE,
  Raspberry Pi Imager, Session, FreeCAD, Joplin, Obsidian, Stellarium,
  OrcaSlicer, Cura). Le fichier est téléchargé avec votre compte (sans mot de
  passe), vérifié par son empreinte quand elle est publiée, l'ancien part à la
  corbeille et les raccourcis qui le lançaient sont corrigés. Une seule copie
  par logiciel et par dossier est mise à jour : la plus récente.
- **Rythme par application** (AppImage, Snap, Flatpak) : à chaque version, une
  fois par semaine, une fois par mois ou jamais. Le choix se fait dans la
  description de la mise à jour, et se change dans Paramètres. Le délai part de
  la date d'installation de la version en place ; ce qui attend est rappelé en
  gris sous la liste. (Snap met aussi à jour ses applications de son côté.)
- **Pilotes** : pilotes recommandés pour le matériel (via `ubuntu-drivers`),
  bouton Activer / Désactiver, et tableau du matériel avec le pilote utilisé.
  La bulle prévient aussi quand Ubuntu recommande une branche plus récente
  que le pilote en service (nvidia-driver-570 → nvidia-driver-580).
- **Mise à niveau** (onglet) : version installée et fin de sa prise en charge,
  choix des versions proposées (LTS seulement — réglé par défaut à l'installation —,
  toutes, jamais, plus en option
  les versions en développement) et tableau des versions d'Ubuntu. Quand une
  nouvelle version sort, un bandeau jaune l'annonce avec **Mettre à niveau…** ;
  après une confirmation, l'assistant officiel d'Ubuntu prend le relais.
- **Se met à jour tout seul** depuis les versions publiées sur GitHub (au
  démarrage puis toutes les 6 h, sans mot de passe). L'assistant administrateur
  télécharge lui-même le paquet depuis l'adresse fixe du dépôt et refuse tout
  paquet qui n'est pas un gestionnaire-maj plus récent. Réglage dans Paramètres.
- **Lancer au démarrage** : la case en bas de la fenêtre (ou dans Paramètres)
  démarre une veille avec la session. Quand des mises à jour arrivent, une
  bulle s'affiche en haut à droite avec **Installer**, **Voir les détails** et
  **Plus tard**. Décocher la case arrête la veille.

| Bulle au démarrage | Pilotes | Mise à niveau |
|---|---|---|
| ![Bulle](docs/bulle.png) | ![Pilotes](docs/pilotes.png) | ![Mise à niveau](docs/mise-a-niveau.png) |

## Réglages

Paramètres… : fréquence de recherche (1 h à 1 semaine), rappel des mises à
jour non installées, Snap, Flatpak, pilotes, AppImage, mises à jour progressives
cochées ou non (décochées par défaut), mot de passe demandé ou non, lancement au
démarrage.
Fichiers : `~/.config/gestionnaire-maj/reglages.json`,
`~/.config/autostart/gestionnaire-maj.desktop`, journal de la veille dans
`~/.cache/gestionnaire-maj/veille.log`.

## Sécurité

Les opérations en administrateur passent par `pkexec` et un petit assistant
(`/usr/libexec/gestionnaire-maj/aide`) qui n'accepte que quelques commandes et
vérifie chaque nom de paquet. Relire la liste des logiciels est permis sans
mot de passe à la personne devant l'écran ; installer demande le mot de passe
(gardé quelques minutes).

La case **Ne plus demander le mot de passe** (Paramètres) écrit
`/etc/polkit-1/rules.d/49-gestionnaire-maj-<compte>.rules` : l'assistant est
alors permis sans mot de passe à ce compte seul, devant l'ordinateur. Tout
programme lancé avec ce compte peut alors installer ou retirer des logiciels.
Décocher la case retire le fichier (la purge du paquet aussi).

## Fabriquer le paquet

    packaging/make-deb.sh

Il faut Rust (cargo) et `dpkg-deb`. Essais sans rien modifier : `GMAJ_SIMULER=1 gestionnaire-maj` (apt en
simulation, sans pkexec).

## Licence

GPL 3 ou ultérieure — voir [LICENSE](LICENSE).
