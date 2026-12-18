# Du premier lancement à la première partie

Le mode Simple vise un premier lancement en deux étapes. Choisis ton profil, vérifie la version détectée et crée ta première instance. Une fois la copie prête, **Jouer** devient l’action principale. Les réglages détaillés restent accessibles dans **Avancé**.

![Profil de départ et progression](images/welcome.png)

## Neuf principes appliqués au lanceur

| Principe | Dans Velyx 0.4.0 | Comment le vérifier |
| --- | --- | --- |
| Loi de Jakob | Barre de navigation à gauche, réglages regroupés et sélecteur de fichiers Windows. | Si la détection échoue, utilise **Parcourir…** pour choisir `Minecraft.Windows.exe`. |
| Effet esthétique | Panorama, tons lavande, contrastes et repères communs aux thèmes clair et sombre. | Change de thème et repère la sélection, le focus et l’action principale. |
| Loi de Hick | Deux questions, trois réponses par question, un choix suggéré et la possibilité de passer. | Démarre sans ouvrir les réglages avancés. |
| Loi de Miller | Les six réglages rapides se répartissent en deux colonnes. Les préréglages conservent les mêmes noms d’un écran à l’autre. | Retrouve **Plusieurs fenêtres** dans **Modules** sans mémoriser les plafonds. |
| Loi de Fitts | Les cartes de départ mesurent au moins 88 points de haut. Pour les six réglages, un clic sur le texte suffit. Sa zone mesure au moins 44 points de haut. | Clique sur la description d’un réglage. Vérifie qu’il change une seule fois. Essaie aussi les flèches sur les cartes. |
| Seuil de Doherty | Les tâches longues signalent leur démarrage. L’import des shaders se fait en arrière-plan et demande un rafraîchissement dès sa fin. | Chronomètre le premier retour visuel, puis la fin du travail séparément. |
| Effet Von Restorff | Le bouton principal se distingue. Les commandes de sélection groupée apparaissent à partir de deux instances. | Avec une seule instance prête, repère **Jouer**. |
| Gradient d’objectif | Le titre et la barre indiquent l’étape 1 sur 2 puis 2 sur 2. | Reviens à la première avec **Modifier mon profil** et vérifie tes choix. |
| Règle du pic-fin | La fin de la préparation confirme que la partie est prête. L’enregistrement précise quand les changements prendront effet. | Modifie un filtre, compare l’aperçu, enregistre et rouvre le profil. |

Le parcours a été essayé au clavier et à la souris avec une installation simulée sous Wine, y compris à 920 × 600. Ces vérifications couvrent les interactions. L’attrait visuel, la facilité de prise en main et le souvenir de la première partie restent à évaluer avec des joueurs.

## Temps de réponse de l’interface

Sur une fenêtre de 1 130 × 735, le premier changement visible a été relevé automatiquement dans la zone de résultat. Le lanceur Windows x64 optimisé tournait sous Wine avec rendu logiciel et écran virtuel Xvfb. Le relevé interroge les pixels à environ 1 ms d’intervalle. La souris reste hors de la zone mesurée.

| Action répétée 12 fois | Médiane | Maximum observé |
| --- | ---: | ---: |
| Appui sur la barre d’intensité d’Aurore → nouvelle couleur du paysage | 16,16 ms | 21,39 ms |
| Relâchement sur le texte du compteur de FPS → mouvement de l’interrupteur | 24,98 ms | 33,40 ms |

Ces deux interactions restent sous le repère de 400 ms dans cet essai. Les temps de copie de l’instance, de démarrage de Minecraft et d’affichage physique sur un écran de joueur restent à mesurer séparément.

## Coût des opérations

Comparaison avec la version 0.3.0 sur la même machine pour chaque paire. Les temps sont arrondis. Plus la valeur est basse, mieux c’est.

| Opération isolée | 0.3.0 | 0.4.0 |
| --- | ---: | ---: |
| Associer 4 instances à 4 chemins de jeu | 4,71 µs | 1,37 µs |
| Associer 16 instances à 16 chemins | 20,64 µs | 5,81 µs |
| Associer 64 instances à 64 chemins | 78,71 µs | 22,47 µs |
| Distribuer quatre événements de rendu à 33 fonctions au total | 264,66 ns | 221,66 ns |
| Distribuer un événement de souris à deux fonctions | 48,03 ns | 40,59 ns |

- Pour les chemins, le même exécutable Rust optimisé compare les deux algorithmes sur des données synthétiques sous Wine. On retient la médiane de cinq séries. La recherche des processus par Windows et le démarrage du jeu sont exclus.
- Pour les événements, les deux versions sont compilées avec GCC sous Linux et exécutées sur le même cœur. On retient la médiane de trois essais alternés, chaque essai regroupant sept séries de 300 000 itérations. Les fonctions de test comptent les appels. Le coût du dessin est exclu.
- Les [commandes de mesure](BUILDING.md#tests) permettent de répéter ces essais. Le gain absolu est de quelques microsecondes ou nanosecondes par opération. Aucun nombre de FPS ne peut en être déduit.

## Rendu et mémoire

Velyx combine jusqu’à huit passes de couleur compatibles à l’import. Une seule copie de l’image suffit pour alimenter les filtres actifs. Les coefficients sont recalculés après modification des réglages. La table de couleurs est réutilisée jusqu’au prochain changement de filtre ou de périphérique. Quand la fenêtre est minimisée, Velyx suspend le dessin de son interface et de ses filtres. Le limiteur reste actif.

La comparaison d’un fichier installé avec sa copie intégrée utilise un tampon de 64 Kio par vérification, même pour une DLL de plusieurs mégaoctets. Cette valeur décrit uniquement le tampon.

Pour mesurer l’effet en jeu, conserve la même version, le même monde de test, la même résolution et les mêmes plafonds. Rejoue le même trajet avec les filtres désactivés puis avec **Aurore**. Relève les FPS et la **Stabilité des images** après échauffement. Répète trois fois, puis recommence avec une deuxième instance dans un autre monde, visible puis minimisée. Note aussi l’utilisation CPU, GPU et mémoire des deux processus.

[Guide de démarrage](DEMARRAGE.md) · [Shaders et limites](DEMARRAGE.md#shaders-java)
