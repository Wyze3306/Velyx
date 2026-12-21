# Démarrer avec Velyx

Il te faut un compte Microsoft qui possède Minecraft pour Windows. Velyx part du jeu installé sur ton ordinateur ou [télécharge la version de ton choix](#télécharger-une-version). Sauvegarde tes mondes avant un changement de version. Pour le premier essai, utilise un monde de test.

[Voir les choix d’interface et les mesures de performance](EXPERIENCE.md)

## Choisir la langue

Sur une nouvelle installation, clique sur **Français** en haut à droite du premier écran. Tu peux aussi ouvrir **Settings → Launcher language → Français**. Le choix du lanceur reste indépendant du réglage **Langue des nouveaux profils**. Tes profils existants conservent leurs noms et leur langue.

## Lancer ta première partie

1. Télécharge [Velyx.exe pour Windows x64](https://github.com/Wyze3306/Velyx/releases/latest/download/Velyx.exe). Le client est inclus. Ouvre le lanceur et garde le mode **Simple**.
2. Choisis **Aventure** pour te repérer dans le monde, **Duel** pour afficher le viseur, les touches et les clics, ou **Minimal** pour garder seulement le compteur de FPS à l’écran.
3. Choisis **Fluidité** pour jouer sur une fenêtre, **Plusieurs fenêtres** pour limiter les parties en arrière-plan ou **Autonomie** pour économiser la batterie. Les plafonds de FPS sont détaillés [plus bas](#choisir-tes-réglages).
4. Clique sur **Continuer**. Tu peux revenir à l’étape précédente avec **Modifier mon profil**. Vérifie la version détectée ou choisis **Télécharger une version**, puis clique sur **Créer l’instance**. Le bouton **Jouer** apparaît quand la copie est prête. Laisse **Charger Velyx en jeu** activé pour utiliser ton profil.

![Les deux questions du premier lancement](images/welcome.png)

Tu peux choisir **Passer** et créer une instance depuis **Accueil**. Pour refaire tes choix, ouvre **Paramètres → Choisir mon profil**. Les prochaines instances en profiteront. Pour une instance existante, ferme la partie, ouvre **Gérer → Utiliser mon profil** puis clique sur **Enregistrer**. Si tu as personnalisé un profil du même nom, Velyx en crée un autre.

Au clavier, utilise **Tab** pour changer de groupe, les **flèches** pour sélectionner une carte et **Entrée** pour valider le bouton actif.

Si Velyx ne trouve pas le jeu, il te propose de le télécharger. Pour un jeu déjà présent, ouvre **Installée sur ce PC**, choisis **Parcourir…** et sélectionne `Minecraft.Windows.exe`. Tu peux aussi coller le chemin du dossier contenant cet exécutable et cliquer sur **Utiliser**. Pour une installation UWP, Windows peut demander d’activer le mode développeur.

Le mode **Simple** et le **Mode sombre** se règlent en bas à gauche. Velyx retient tes préférences. Au premier lancement du client en mode Simple, un seul écran rappelle les raccourcis. Clique sur **Jouer** ou sur **Ouvrir le menu**.

## Télécharger une version

![Nouvelle instance avec une version à télécharger et un compte d’exemple](images/download.png)

1. Dans **Nouvelle instance**, ouvre **Télécharger une version** et choisis-la dans la liste. Elle contient les versions Xbox / GDK depuis la 1.21.120. L’interrupteur **Preview** affiche les versions en avance. Celles que Velyx prend en charge sont indiquées.
2. Clique sur **Se connecter** et choisis le compte Microsoft qui a acheté Minecraft. La fenêtre appartient à Microsoft : Velyx ne voit jamais ton mot de passe.
3. Clique sur **Télécharger et créer l’instance**. Une version pèse environ 2 Go. Prévois 6 Go d’espace libre.

Tu peux cliquer sur **Annuler** ou fermer Velyx pendant le téléchargement. Il reprend où il en était la prochaine fois. Pour changer la version d’une instance, passe en mode **Avancé** et ouvre **Gérer → Changer de version**. Sauvegarde tes mondes avant.

Si Microsoft refuse la licence, vérifie que c’est bien le compte qui a acheté le jeu. Un compte est limité à 10 appareils : **Voir mes appareils** ouvre la page où retirer ceux que tu n’utilises plus.

Les versions téléchargées sont dans `%APPDATA%\Velyx\versions`. Tu peux les supprimer depuis la même page : tes instances gardent leurs propres fichiers. Le compte choisi reste dans `%APPDATA%\Velyx\microsoft-account`, chiffré pour ton utilisateur Windows.

## Découvrir l’accueil

![Accueil avec trois instances et deux serveurs d’exemple](images/home.png)

Le grand bouton **Jouer** relance ta dernière partie. Juste en dessous, tu retrouves tes deux premiers serveurs et ta dernière sauvegarde. Tes instances suivent, avec **Gérer** et **Jouer** pour chacune.

**Ctrl + K**, ou la loupe en haut à gauche, ouvre la recherche rapide. Tape quelques lettres pour changer de page, lancer une instance ou rejoindre un serveur, puis appuie sur **Entrée**.

## Rejoindre un serveur

![Page Serveurs avec des serveurs d’exemple](images/servers.png)

Dans **Serveurs**, ajoute une adresse. Le port 19132 est utilisé si tu n’en précises pas. La page affiche le nombre de joueurs et rafraîchit la liste toutes les 30 secondes tant qu’elle est à l’écran.

- **Jouer** ouvre Minecraft et rejoint directement le serveur. Il faut une instance Xbox / GDK dont la partie est fermée.
- Avec une instance UWP, ou si le jeu est déjà ouvert, **Copier** place l’adresse dans le presse-papiers. Colle-la dans Minecraft.
- Le menu **···** permet de modifier, de réordonner ou de retirer un serveur. Les deux premiers apparaissent sur l’accueil.

« Pas de réponse » ne veut pas toujours dire que le serveur est fermé. Certains serveurs ne répondent pas à cette demande.

## Sauvegarder tes mondes

![Page Mondes avec un monde d’exemple et sa sauvegarde](images/worlds.png)

Ferme la partie, ouvre **Mondes** et clique sur **Sauvegarder**. Chaque sauvegarde est un fichier `.mcworld` que Minecraft sait aussi importer. **Dossier des sauvegardes** les affiche dans Windows.

- **Restaurer en copie** ajoute la sauvegarde à côté du monde actuel. Velyx ne remplace et ne supprime jamais un monde.
- **Options → Sauvegarder avant chaque lancement** crée une sauvegarde quand le monde a changé depuis la précédente. Tu choisis combien en garder, cinq par défaut. Seules les anciennes sauvegardes automatiques sont supprimées. Celles que tu fais toi-même restent.

Le lancement attend la fin d’une sauvegarde automatique. Pour un très gros monde, préfère les sauvegardes à la main. Les sauvegardes restent sur le même disque que Velyx. Copie les plus importantes ailleurs.

## Suivre ton temps de jeu

![Page Temps de jeu avec des données d’exemple](images/playtime.png)

**Temps de jeu** montre aujourd’hui, les 7 derniers jours, le total, ta plus longue série et la répartition par instance. Le client compte ses parties même si le lanceur est fermé. Sans le client, le lanceur compte les parties qu’il voit ouvertes. Rien n’est envoyé en ligne.

## Utiliser seulement la DLL

Tu préfères ton Minecraft habituel, sans passer par le lanceur ? Télécharge [Velyx-Injector.exe](https://github.com/Wyze3306/Velyx/releases/latest/download/Velyx-Injector.exe) et [Velyx.dll](https://github.com/Wyze3306/Velyx/releases/latest/download/Velyx.dll) dans le même dossier. Ouvre le jeu, puis clique sur **Injecter**. L’injecteur ne fait rien d’autre.

- **Injecter dès que Minecraft s’ouvre** laisse l’injecteur surveiller le jeu à ta place.
- **Changer…**, ou un glisser-déposer sur la fenêtre, choisit une autre DLL.
- Dans un script, `Velyx-Injector.exe --inject --wait 60` attend le jeu, injecte et se ferme.

La DLL contient ses polices, ses traductions et ses données de compatibilité. Elle fonctionne donc seule, y compris avec un autre injecteur. Au premier chargement, elle les range dans `%APPDATA%\Velyx\assets`.

## Préparer deux instances

1. Dans **Comptes**, ajoute deux noms, par exemple *Principal* et *Secondaire*. Utilise **Modifier** pour associer le premier à ton instance existante. Pour le second, clique sur **+ Instance**, vérifie l’installation et valide.
2. Dans **Accueil**, coche les deux parties et clique sur **Lancer la sélection**. Les jeux démarrent par groupes de quatre au maximum. Vérifie le gamertag dans chaque fenêtre.
3. Pour retrouver la même sélection, coche au moins deux parties fermées et clique sur **Épingler**. **Lancer mon groupe** ouvre les membres disponibles et ignore les parties déjà ouvertes ou archivées. Le bouton **×** détache le groupe et conserve les fichiers.

**Gérer** permet de renommer chaque instance et de lancer Bedrock seul en décochant **Charger Velyx en jeu**. En mode Avancé, le survol de la mémoire affichée pour chaque partie donne son numéro de processus. Les pages mémoire partagées peuvent être comptées dans plusieurs fenêtres.

![Sélection groupée de trois instances d’exemple](images/instances.png)

## Vérifier les comptes Xbox

Les noms et les gamertags servent de repères. Connecte-toi directement dans Minecraft et vérifie le gamertag dans chaque fenêtre. Velyx ne demande et ne conserve aucun mot de passe ni jeton Microsoft.

- **UWP** utilise une identité de paquet distincte par instance et les dossiers de données correspondants.
- **Xbox / GDK** démarre l’exécutable depuis chaque copie. Sous un même utilisateur Windows, les sessions Xbox, les réglages et les mondes peuvent rester communs. N’ouvre jamais le même monde dans deux fenêtres.

### Lancer ensemble sur Xbox / GDK

Ce parcours expérimental utilise **un utilisateur Windows par compte Xbox**. Le jeu doit fonctionner avec sa licence pour chaque utilisateur. Les versions 1.26.52 et plus récentes peuvent être sélectionnées. La possibilité de garder deux connexions Xbox actives dépend de Minecraft et de Gaming Services.

1. Place `Velyx.exe` dans un dossier de confiance lisible par les deux utilisateurs, par exemple sous `Program Files`. Utilise des comptes Windows standard. Ouvre une session Windows au moins une fois avec chacun, lance Minecraft et connecte le compte Xbox voulu.
2. Dans **Comptes → Jouer à plusieurs**, choisis une instance GDK dans **Mon instance**. Déplie **Configurer les autres utilisateurs Windows** et indique jusqu’à trois autres utilisateurs Windows, un par ligne, par exemple `MONPC\Alex`. Enregistre.
3. Utilise **Préparer** pour ouvrir Velyx sous l’autre utilisateur. Windows demande le mot de passe de son compte dans sa propre fenêtre. Crée une instance avec cet utilisateur. Dans **Comptes**, choisis son instance et enregistre. Tu peux laisser vide la liste des autres utilisateurs. Ferme ce deuxième lanceur.
4. Dans le premier lanceur, clique sur **Lancer ensemble**. Termine chaque invite Windows. Un petit processus Velyx reste en veille pour chaque session secondaire jusqu’à la fermeture du jeu. Velyx confirme les processus puis te laisse vérifier les gamertags dans les menus des jeux.
5. Pour valider le résultat, ouvre deux mondes de test différents. Ferme une fenêtre, puis vérifie que l’autre répond et garde son gamertag. Répète avec le client activé. Si la connexion Xbox est commune ou refusée, essaye des sessions Windows interactives séparées. La présence de deux processus ne garantit pas deux connexions Xbox distinctes.

Pour retirer ton accord au lancement groupé, sélectionne **Aucune instance** puis **Enregistrer** dans la session concernée. Les instances et les mondes sont conservés.

![Association de deux comptes d’exemple et choix d’une session Windows](images/accounts.png)

## Choisir tes réglages

Ferme l’instance à modifier puis ouvre **Modules**. En mode Simple, choisis l’instance, clique sur un préréglage et ajuste les six interrupteurs si tu le souhaites. Clique sur **Enregistrer**. Les changements prennent effet à la prochaine partie avec le client Velyx activé.

| Préréglage | Fenêtre active | Autres fenêtres | Menus |
| --- | ---: | ---: | ---: |
| Fluidité | 120 FPS | 30 FPS | 60 FPS |
| Plusieurs fenêtres | 90 FPS | 10 FPS | 30 FPS |
| Autonomie | 60 FPS | 15 FPS | 30 FPS |

Ce sont des plafonds. Le mode Autonomie ajoute un plafond de 40 FPS sur batterie. Le client allège les effets du menu lorsque la fréquence baisse. Le préréglage s’applique au profil de démarrage de l’instance choisie. Pour jouer à plusieurs, applique **Plusieurs fenêtres** à chaque profil concerné. Un profil de serveur peut ensuite prendre le relais.

![Préréglages et interrupteurs du mode Simple](images/simple.png)

En jeu, **Inser** ouvre le menu par défaut, **Ctrl + K** lance la recherche et **F6** ouvre l’éditeur du HUD. Le menu Simple propose huit modules essentiels, les favoris, les thèmes et les diagnostics. Tu peux changer de mode pendant la partie. Le prochain lancement reprend celui du lanceur.

![Menu Velyx en jeu, affiché sur une scène de test](images/ingame.png)

## Animations Java

Dans **Modules → Animations Java**, clique sur **Importer le pack**. Le pack est déjà dans le lanceur, il n’y a rien à télécharger. Une fois l’import terminé, va dans **Paramètres → Ressources globales → Mes packs**. Active **Velyx · Java Motion** et place-le au-dessus des autres packs qui modifient les mains. Recommence pour chaque utilisateur. Ce pack de ressources original modifie le balancement en marchant et le mouvement de la main et de l’objet tenu à la première personne. Il fonctionne indépendamment du client. Désactive-le dans les ressources globales pour revenir aux mouvements habituels.

**Activer le viseur et le sprint** puis **Enregistrer** applique deux réglages du client. Le viseur donne un repère visuel après le clic gauche. Sa durée est réglable et indépendante du délai d’attaque réel. L’élargissement du champ de vision au sprint dépend de la compatibilité du jeu. En mode Avancé, ces raccourcis se trouvent dans **Modules → Profil**. Pour annuler les effets, décoche l’indicateur dans le viseur et désactive **FOV dynamique (Java)**.

## Shaders Java

1. Ferme la partie et sélectionne ton instance dans **Modules → Shaders Java**. Choisis **Soleil** pour des couleurs chaudes, ou **Aurore** pour des ombres bleutées et des tons pêche.
2. Compare les deux paysages et ajuste **Intensité**. L’aperçu utilise une image d’exemple. Clique en dehors du menu, puis sur **Enregistrer**.
3. Relance le jeu avec le client Velyx activé. Pour annuler, reviens dans **Shaders Java → Retirer**, puis **Enregistrer**.

![Comparaison des couleurs avant et après le filtre Aurore](images/shaders.png)

### Importer ton propre pack

Clique sur **Importer…** ou dépose un fichier sur la page **Modules**. Tu peux charger un fragment UTF-8 `.fsh` ou `.glsl` de 64 Kio maximum, ou un ZIP de 8 Mio maximum contenant au plus 256 entrées. Velyx traite jusqu’à huit passes de couleur, dans l’ordre `composite.fsh`, `composite1.fsh` à `composite99.fsh` puis `final.fsh`. Les fichiers peuvent se trouver à la racine du ZIP ou dans un même dossier `shaders`. Les inclusions simples de fichiers `.glsl` restent dans le pack, sans inclusion imbriquée.

Si d’autres effets sont incompatibles mais que la passe finale fonctionne seule, Velyx te propose **Couleurs finales seules**. Elle prend alors les couleurs de Bedrock comme entrée. L’image peut différer du pack Java d’origine. Ton profil reste intact tant que tu ne confirmes pas ce choix et que tu n’enregistres pas.

### Effets compatibles

- [Soleil](../packs/soleil/shaders/final.fsh) montre une correction simple. [Aurore](../packs/aurore/shaders) combine une courbe de contraste, un réglage gamma et un mélange de couleurs.
- Les effets lisent la couleur du pixel courant. Les calculs complexes sont échantillonnés sur une grille de 17 × 17 × 17 couleurs. Les transitions très abruptes peuvent s’adoucir. Le client réutilise la table en jeu. Sur un appareil sans prise en charge des tables 3D Direct2D, les filtres à matrice restent disponibles.
- Les packs Iris ou OptiFine complets ne peuvent pas être exécutés tels quels. L’éclairage dynamique, les ombres portées, l’eau, les reflets, le flou, les effets animés et la profondeur demandent des données supplémentaires du moteur. Le code importé n’est jamais envoyé au pilote graphique.

## Vérifier les modules dans le jeu

Avec le client chargé, ouvre **Inser → Diagnostics → Tester les modules** dans un monde privé. Chaque module a une consigne. Sélectionne **Validé** ou **Échec** après avoir fait le test. **À tester** efface ton choix. Un module bloqué affiche sa raison. Clique sur **Exporter JSON** pour garder les résultats et les versions dans le dossier `logs` du client, sous le nom `modules-<jeu>-<client>-<session>.json`. Aucune observation n’est envoyée en ligne.

Le catalogue contient 73 modules, dont 70 réglables par profil et 3 pour l’interface. **Stabilité des images** mesure la part des 512 dernières images respectant le temps cible avec 5 % de tolérance. Ne confonds pas les résultats de la liste de contrôle en jeu avec les tests automatisés du registre.

## Aller plus loin en mode Avancé

Dans **Gérer**, choisis le profil de démarrage et enregistre. Dans **Modules**, la recherche porte sur les noms et les réglages. La couleur violette indique les modules actifs. Les raccourcis **Maintenir** et **Une fois** agissent uniquement à la demande. **Enregistrer** sauvegarde le profil affiché. Annule ou enregistre tes changements avant de quitter la page.

Le bouton **Profil** permet de dupliquer le profil affiché et de choisir les serveurs qui l’activent automatiquement. Chaque copie commence sans règle de serveur pour éviter les conflits avec l’original.

![Éditeur de modules sur un profil d’exemple](images/modules.png)

Le catalogue inclut les modules qui ont besoin de données du jeu. L’écran **Diagnostics** en jeu indique ce qui est disponible pour ta version. Le pack inclus dans Velyx 0.5.0 couvre les exécutables 1.26.44.3, 1.26.45.1, 1.26.50.27 et 1.26.51.1. La version 1.26.52 demande une vérification séparée. La perspective automatique attend encore les données d’état du joueur.

## Si tu utilises Patcher

**Avancé → Patcher** ouvre les dix réglages du fichier commun `%APPDATA%\Minecraft Bedrock\mods\patcherconf.json`. Ferme Minecraft avant d’enregistrer. Si le fichier manque, **Créer le fichier** le crée à ta demande. Si un champ est invalide, corrige-le dans l’éditeur. Pour revenir à la copie précédente, clique sur **Restaurer**, vérifie les valeurs puis clique sur **Enregistrer**.

Tu peux reprendre certains choix dans Velyx sans installer Patcher.

- Dans **Modules → Profil**, **Importer Fullbright depuis Patcher** reprend l’état activé ou désactivé pour le filtre **Clarté**. Clique sur **Enregistrer**.
- Dans **Gérer → Graphismes**, le bouton de caméra reprend les préférences de réduction du balancement et des secousses lorsque les options correspondantes existent déjà dans `options.txt`. Ce sont les options générales de Bedrock. Leur effet peut différer de celui du module de caméra de Patcher.

Les effets propres à [Patcher](https://github.com/Zwuiix-cmd/patcher) demandent une version compatible de ce client séparé. Velyx n’installe aucune DLL Patcher et ne modifie pas son binaire. Sur les serveurs, vérifie les règles applicables aux modules.

## Retrouver les fichiers

Passe en mode **Avancé** pour afficher les chemins, les réglages graphiques et l’archivage.

- La bibliothèque est dans `%APPDATA%\Velyx\launcher.json`. Le premier enregistrement conserve les anciens fichiers de comptes et d’instances.
- Tes serveurs sont dans `%APPDATA%\Velyx\servers.json`, le temps de jeu compté par le lanceur dans `playtime.json` et les sauvegardes de mondes dans le dossier `backups`.
- Dans **Gérer**, tu peux ouvrir les fichiers du client. GDK utilise `%APPDATA%\Velyx\clients\<id>\profiles`. UWP utilise `%LOCALAPPDATA%\Packages\<famille>\LocalState\Velyx\profiles`. Le premier accès reprend les profils, thèmes et réglages existants. Les changements ultérieurs restent propres à l’instance.
- Avant de remplacer un profil déjà présent, l’éditeur conserve `profile.before-launcher.json` dans le même dossier. Pour le restaurer, ferme le jeu et le lanceur, puis copie cette sauvegarde sur `profile.json`.
- Le module **Journal du chat**, désactivé par défaut, écrit un fichier texte par jour dans le dossier `chat`, à côté de `profiles`. Il reste sur ton ordinateur.
- **Archiver** masque une instance et conserve ses fichiers. **Archives** permet de la retrouver.
- **Graphismes → Restaurer l’original** remet la première sauvegarde de `options.txt`. Sur GDK, ferme tous les jeux qui utilisent ce fichier.

## Si le jeu ne démarre pas

Vérifie que Minecraft démarre depuis l’application Xbox et que Gaming Services est à jour. Essaie ensuite une instance seule, client Velyx désactivé. Pour une ancienne copie Xbox qui échoue avec `0x80070490`, essaie une nouvelle instance depuis le dossier **Content** de l’installation d’origine. Conserve l’ancienne jusqu’à vérification des mondes et de la connexion. Le délai de détection est réglable dans **Paramètres**.
