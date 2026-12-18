# Démarrer avec Velyx

Velyx utilise une installation de Minecraft Bedrock pour Windows x64 à laquelle tu as déjà accès. Sauvegarde tes mondes avant un changement de version. Pour le premier essai, utilise un monde de test.

## Lancer ta première partie

Ouvre `Velyx.exe` et garde le mode **Simple**. Clique sur **Créer une instance**. Velyx propose un nom et cherche Minecraft. Vérifie la version détectée puis clique sur **Créer l’instance**. Le bouton **Jouer** apparaît quand la copie est prête.

Si Velyx ne trouve pas le jeu, colle le chemin du dossier qui contient `Minecraft.Windows.exe` puis clique sur **Utiliser ce dossier**. Pour une installation UWP, Windows peut demander d’activer le mode développeur.

Le mode **Simple** et le **Mode sombre** se règlent en bas à gauche. Velyx retient tes préférences. Au premier lancement du client en mode Simple, un seul écran rappelle les raccourcis. Clique sur **Jouer** ou sur **Ouvrir le menu**.

## Préparer deux instances

1. Dans **Comptes**, ajoute deux noms, par exemple *Principal* et *Secondaire*. Utilise **Modifier** pour associer le premier à ton instance existante. Pour le second, clique sur **+ Instance**, vérifie l’installation et valide.
2. Dans **Instances**, coche les deux parties et clique sur **Lancer la sélection**. Les jeux démarrent par groupes de quatre au maximum. Vérifie le gamertag dans chaque fenêtre.
3. Pour retrouver la même sélection, coche au moins deux parties fermées et clique sur **Épingler**. **Lancer mon groupe** ouvre les membres disponibles et ignore les parties déjà ouvertes ou archivées. Le bouton **×** détache le groupe et conserve les fichiers.

**Gérer** permet de renommer chaque instance et de lancer Bedrock seul en décochant **Charger Velyx en jeu**. En mode Avancé, le survol de la mémoire affichée pour chaque partie donne son numéro de processus. Les pages mémoire partagées peuvent être comptées dans plusieurs fenêtres.

![Sélection groupée de trois instances d’exemple](images/instances.png)

## Vérifier les comptes Xbox

Les noms et les gamertags servent de repères. Connecte-toi directement dans Minecraft et vérifie le gamertag dans chaque fenêtre. Velyx ne demande et ne conserve aucun mot de passe ni jeton Microsoft.

- **UWP** utilise une identité de paquet distincte par instance et les dossiers de données correspondants.
- **Xbox / GDK** démarre l’exécutable depuis chaque copie. Sous un même utilisateur Windows, les sessions Xbox, les réglages et les mondes peuvent rester communs. N’ouvre jamais le même monde dans deux fenêtres.

Pour séparer les environnements GDK, utilise **Comptes → Séparer les sessions Xbox** avec un autre utilisateur Windows existant disposant des droits nécessaires. Place Velyx dans un dossier lisible par les deux utilisateurs. Windows lance sa propre invite d’authentification. Dans le second lanceur, crée l’instance et connecte-toi en jeu. Selon Gaming Services, il peut être nécessaire d’ouvrir une session Windows interactive pour cet utilisateur. La licence et les restrictions de Minecraft restent applicables.

![Association de deux comptes d’exemple et choix d’une session Windows](images/accounts.png)

## Choisir tes réglages

Ferme l’instance à modifier puis ouvre **Modules**. En mode Simple, choisis l’instance, clique sur un préréglage et ajuste les six interrupteurs si tu le souhaites. Clique sur **Enregistrer**. Les changements prennent effet à la prochaine partie avec le client Velyx activé.

| Préréglage | Fenêtre active | Autres fenêtres | Menus |
| --- | ---: | ---: | ---: |
| Équilibré | 120 FPS | 30 FPS | 60 FPS |
| Multi-instance | 90 FPS | 10 FPS | 30 FPS |
| Portable | 60 FPS | 15 FPS | 30 FPS |

Ce sont des plafonds. Le mode Portable ajoute un plafond de 40 FPS sur batterie. Le client allège les effets du menu lorsque la fréquence baisse. Le préréglage s’applique au profil de démarrage de l’instance choisie. Pour jouer à plusieurs, applique **Multi-instance** à chaque profil concerné. Un profil de serveur peut ensuite prendre le relais.

![Préréglages et interrupteurs du mode Simple](images/simple.png)

En jeu, **Inser** ouvre le menu par défaut, **Ctrl + K** lance la recherche et **F6** ouvre l’éditeur du HUD. Le menu Simple propose huit modules essentiels, les favoris, les thèmes et les diagnostics. Tu peux changer de mode pendant la partie. Le prochain lancement reprend celui du lanceur.

## Aller plus loin en mode Avancé

Dans **Gérer**, choisis le profil de démarrage et enregistre. Dans **Modules**, la recherche porte sur les noms et les réglages. La couleur violette indique les modules actifs. Les raccourcis **Maintenir** et **Une fois** agissent uniquement à la demande. **Enregistrer** sauvegarde le profil affiché. Annule ou enregistre tes changements avant de quitter la page.

Le bouton **Profil** permet de dupliquer le profil affiché et de choisir les serveurs qui l’activent automatiquement. Chaque copie commence sans règle de serveur pour éviter les conflits avec l’original.

![Éditeur de modules sur un profil d’exemple](images/modules.png)

Le catalogue inclut les modules qui ont besoin de données du jeu. L’écran **Diagnostics** en jeu indique ce qui est disponible pour ta version. Le pack inclus dans la compilation de test couvre les exécutables 1.26.44.3, 1.26.45.1, 1.26.50.27 et 1.26.51.1. La version 1.26.52 demande une vérification séparée. La perspective automatique attend encore les données d’état du joueur.

## Si tu utilises Patcher

**Avancé → Patcher** ouvre les dix réglages du fichier commun `%APPDATA%\Minecraft Bedrock\mods\patcherconf.json`. Ferme Minecraft avant d’enregistrer. Si le fichier manque, **Créer le fichier** le crée à ta demande. Si un champ est invalide, corrige-le dans l’éditeur. Pour revenir à la copie précédente, clique sur **Restaurer**, vérifie les valeurs puis clique sur **Enregistrer**.

Tu peux reprendre certains choix dans Velyx sans installer Patcher.

- Dans **Modules → Profil**, **Importer Fullbright depuis Patcher** reprend l’état activé ou désactivé pour le filtre **Clarté**. Clique sur **Enregistrer**.
- Dans **Gérer → Graphismes**, le bouton de caméra reprend les préférences de réduction du balancement et des secousses lorsque les options correspondantes existent déjà dans `options.txt`. Ce sont les options générales de Bedrock. Leur effet peut différer de celui du module de caméra de Patcher.

Les effets propres à [Patcher](https://github.com/Zwuiix-cmd/patcher) demandent une version compatible de ce client séparé. Velyx n’installe aucune DLL Patcher et ne modifie pas son binaire. Sur les serveurs, vérifie les règles applicables aux modules.

## Retrouver les fichiers

Passe en mode **Avancé** pour afficher les chemins, les réglages graphiques et l’archivage.

- La bibliothèque est dans `%APPDATA%\Velyx\launcher.json`. Le premier enregistrement conserve les anciens fichiers de comptes et d’instances.
- Dans **Gérer**, tu peux ouvrir les fichiers du client. GDK utilise `%APPDATA%\Velyx\clients\<id>\profiles`. UWP utilise `%LOCALAPPDATA%\Packages\<famille>\LocalState\Velyx\profiles`. Le premier accès reprend les profils, thèmes et réglages existants. Les changements ultérieurs restent propres à l’instance.
- Avant de remplacer un profil déjà présent, l’éditeur conserve `profile.before-launcher.json` dans le même dossier. Pour le restaurer, ferme le jeu et le lanceur, puis copie cette sauvegarde sur `profile.json`.
- **Archiver** masque une instance et conserve ses fichiers. **Archives** permet de la retrouver.
- **Graphismes → Restaurer l’original** remet la première sauvegarde de `options.txt`. Sur GDK, ferme tous les jeux qui utilisent ce fichier.

## Si le jeu ne démarre pas

Vérifie que Minecraft démarre depuis l’application Xbox et que Gaming Services est à jour. Essaie ensuite une instance seule, client Velyx désactivé. Pour une ancienne copie Xbox qui échoue avec `0x80070490`, essaie une nouvelle instance depuis le dossier **Content** de l’installation d’origine. Conserve l’ancienne jusqu’à vérification des mondes et de la connexion. Le délai de détection est réglable dans **Paramètres**.
