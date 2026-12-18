# Démarrer avec Velyx

Velyx utilise une installation de Minecraft Bedrock pour Windows x64 à laquelle tu as déjà accès. Sauvegarde tes mondes avant un changement de version. Pour le premier essai, utilise un monde de test.

## Préparer deux instances

1. Lance `Velyx.exe` depuis une session Windows normale. Dans **Comptes**, ajoute deux noms, par exemple *Principal* et *Secondaire*. Tu peux préciser le gamertag, la couleur et une note.
2. Dans **Instances**, clique sur **Nouvelle instance**. Donne-lui un nom et choisis le premier compte. Sélectionne une installation détectée ou colle le chemin du dossier qui contient `Minecraft.Windows.exe` puis clique sur **Utiliser ce dossier**.
3. Clique sur **Créer l’instance**. Répète ces étapes pour le second compte. Si Windows demande le mode développeur pour une installation UWP, active-le dans les paramètres Windows avant de réessayer.
4. Dans **Gérer**, choisis le profil de démarrage et enregistre. Tu peux décocher **Charger Velyx en jeu** pour tester Bedrock seul.
5. Coche les deux instances puis clique sur **Lancer la sélection**. Chaque instance ouverte affiche son propre numéro de processus. Les erreurs sont indiquées sous le nom de l’instance concernée.

![Sélection groupée de trois instances d’exemple](images/instances.png)

## Vérifier les comptes Xbox

Les noms et les gamertags servent de repères. Connecte-toi directement dans Minecraft et vérifie le gamertag dans chaque fenêtre. Velyx ne demande et ne conserve aucun mot de passe ni jeton Microsoft.

- **UWP** utilise une identité de paquet distincte par instance et les dossiers de données correspondants.
- **Xbox / GDK** démarre l’exécutable depuis chaque copie. Sous un même utilisateur Windows, les sessions Xbox, les réglages et les mondes peuvent rester communs. N’ouvre jamais le même monde dans deux fenêtres.

Pour séparer les environnements GDK, utilise **Comptes → Séparer les sessions Xbox** avec un autre utilisateur Windows existant disposant des droits nécessaires. Place Velyx dans un dossier lisible par les deux utilisateurs. Windows lance sa propre invite d’authentification. Dans le second lanceur, crée l’instance et connecte-toi en jeu. Selon Gaming Services, il peut être nécessaire d’ouvrir une session Windows interactive pour cet utilisateur. La licence et les restrictions de Minecraft restent applicables.

![Association de deux comptes d’exemple et choix d’une session Windows](images/accounts.png)

## Personnaliser les modules

Ferme l’instance à modifier, ouvre **Modules**, puis choisis l’instance et le profil. La recherche porte sur les noms et les réglages. Le vert indique les modules activés. Les raccourcis **Maintenir** et **Une fois** agissent uniquement à la demande. **Enregistrer** sauvegarde le profil affiché. Pour l’utiliser au démarrage, sélectionne ce profil dans **Gérer**. En jeu, la touche **Inser** ouvre le menu par défaut.

Le bouton **Profil** permet de dupliquer le profil affiché sous un autre nom et de choisir les serveurs qui l’activent automatiquement. Chaque copie commence sans règle de serveur pour éviter les conflits avec l’original.

![Éditeur de modules sur un profil d’exemple](images/modules.png)

Le catalogue inclut les modules qui ont besoin de données du jeu. L’écran **Diagnostics** en jeu indique ce qui est disponible pour ta version. Le pack inclus dans la compilation de test couvre les exécutables 1.26.44.3, 1.26.45.1, 1.26.50.27 et 1.26.51.1. La version 1.26.52 demande une vérification séparée. La perspective automatique attend encore les données d’état du joueur.

## Retrouver les fichiers

- La bibliothèque est dans `%APPDATA%\Velyx\launcher.json`. Le premier enregistrement conserve les anciens fichiers de comptes et d’instances.
- Dans **Gérer**, tu peux ouvrir les fichiers du client. GDK utilise `%APPDATA%\Velyx\clients\<id>\profiles`. UWP utilise `%LOCALAPPDATA%\Packages\<famille>\LocalState\Velyx\profiles`. Le premier accès reprend les profils, thèmes et réglages existants. Les changements ultérieurs restent propres à l’instance.
- Avant de remplacer un profil déjà présent, l’éditeur conserve `profile.before-launcher.json` dans le même dossier. Pour le restaurer, ferme le jeu et le lanceur, puis copie cette sauvegarde sur `profile.json`.
- **Archiver** masque une instance et conserve ses fichiers. **Archives** permet de la retrouver.
- **Graphismes → Restaurer l’original** remet la première sauvegarde de `options.txt`. Sur GDK, ferme tous les jeux qui utilisent ce fichier.

## Si le jeu ne démarre pas

Vérifie que Minecraft démarre depuis l’application Xbox et que Gaming Services est à jour. Essaie ensuite une instance seule, client Velyx désactivé. Pour une ancienne copie Xbox qui échoue avec `0x80070490`, essaie une nouvelle instance depuis le dossier **Content** de l’installation d’origine. Conserve l’ancienne jusqu’à vérification des mondes et de la connexion. Le délai de détection est réglable dans **Paramètres**.
