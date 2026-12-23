# À faire

## À essayer avec un vrai module

- [ ] Remettre les contacts et les canaux d'une sauvegarde dans le module
- [ ] Ajouter, supprimer et partager un canal ; supprimer un contact
- [ ] Renvoyer un message privé par un nouveau chemin
- [ ] Mise à jour automatique sur un vrai Windows et un vrai Linux
- [ ] Passage d'une 1.1.5 Linux à la 1.1.6 sur un vrai Linux : noms sans espace et liens aux anciennes places
- [ ] Notifications et leur son sur un vrai macOS, Windows et Linux
- [ ] Icône près de l'horloge sur macOS et Windows, et point rouge sur l'icône de la barre des tâches sous Windows et Linux
- [ ] Ajouter et supprimer plusieurs canaux et contacts d'un coup
- [ ] Traduire un message avec MyMemory, avec et sans adresse e-mail, et le message quand la limite du jour est atteinte
- [ ] Point rouge sous Linux avec Wayland, qui ne laisse pas une application changer son icône de fenêtre

## Module et relais

- [ ] Contrôle de « Mon module » en langage clair : horloge décalée, pas de position, batterie faible, région absente, avec un bouton pour corriger quand c'est possible
- [ ] Configurer et piloter à distance, seulement si la personne l'active (opt-in)
- [ ] Enregistrer le mot de passe de son relais pour le configurer dans l'app
- [ ] Synchroniser l'horloge automatiquement au-delà d'un écart à choisir en secondes. Aujourd'hui, l'app la règle à chaque connexion et sur demande.
- [ ] Mettre à jour le micrologiciel du module Companion et du relais
- [ ] Historique des tests de chaque relais, pour comparer les positions d'antenne
- [ ] Connexion par câble USB, en plus du Bluetooth
- [ ] Télémétrie des capteurs : demander à un contact ses mesures (température, humidité, batterie…), les garder et les montrer en courbes sur sa fiche
- [ ] MQTT, seulement si la personne l'active : recevoir et envoyer les messages du réseau par internet via un serveur MQTT choisi, et y partager ou y lire la télémétrie. À prévoir avec un avertissement clair, car ce qui passe par ce serveur quitte la radio.

## Messages

- [ ] « Relayé N fois » sous ses propres messages de canal, en comptant les répétitions que la radio réentend
- [ ] Notes personnelles sur la fiche d'un contact ou d'un relais, gardées seulement sur l'ordinateur
- [ ] Messages écrits pendant que le module est déconnecté, envoyés seuls à la reconnexion, même après un redémarrage de l'app
- [ ] Garder les brouillons quand on change de conversation ou qu'on relance l'app
- [ ] Repère « nouveaux messages » à l'endroit où on s'était arrêté

## Application

- [ ] Traduire avec un serveur LibreTranslate choisi par la personne (adresse et clé dans les réglages), par exemple celui du hackerspace, à la place de MyMemory
- [ ] Traduire sur l'ordinateur, sans internet, avec les modèles libres de Firefox (Bergamot)

- [x] Ne plus publier l'archive Linux à l'ancien nom (`Tchiniss-Companion-Linux-…`) : GitHub la confondait avec la nouvelle (majuscules ignorées)
- [ ] Signer l'app pour macOS et Windows
- [ ] Installeur pour macOS et Windows
- [ ] Signer les mises à jour avec une clé, si d'autres personnes publient un jour des versions
- [ ] Télémétrie de l'app (« call home »). À prévoir avec un accord demandé d'abord et la liste de ce qui est envoyé : clé publique du module, version, système et langue. Jamais de message ni de position.

# Fait

- [x] « Traduire » sous un message dans une autre langue, avec MyMemory, après un accord qui dit ce qui part sur internet
- [x] Supprimer plusieurs canaux ou contacts d'un coup, après une seule confirmation
- [x] Ajouter plusieurs canaux ou contacts d'un coup, en collant une liste de liens
- [x] Notifications de message privé, avec un son, en respectant la sourdine
- [x] Renvoi automatique d'un message non confirmé, après 15 secondes, 1 minute puis 3 minutes, avec un bouton pour l'annuler
- [x] Recherche dans les messages
- [x] Exporter une conversation en fichier texte
- [x] Icône près de l'horloge sur macOS et Windows, et point rouge sur l'icône de la barre des tâches sous Windows et Linux
- [x] Sous Linux, programme, dossier et données en `tchiniss-companion`, sans espace, avec migration des anciennes installations
- [x] Ajouter un canal par son lien, sa clé ou l'image de son QR code, en créer un, et le partager
- [x] Sauvegarder aussi les canaux du module
- [x] QR code de son module et de chaque contact
- [x] Conversations en favori ou en sourdine (ni compteur ni pastille)
- [x] Supprimer un canal ou un contact, après confirmation
- [x] Colonne des conversations ajustable à la souris
- [x] Confirmation avant de fermer l'app, sauf pour « Redémarrer maintenant »
- [x] Nombre de messages non lus sur l'icône du Dock (macOS)
- [x] Mises à jour automatiques, installées à la fermeture de l'app
- [x] Fenêtre « Quoi de neuf » après une mise à jour
- [x] Réglages : sauvegarde, recherche de mises à jour et nouveautés
- [x] Bouton pour mettre le module à l'heure
- [x] Nombre de messages non lus dans le titre de la fenêtre
- [x] Essai avec un vrai module
- [x] Signaler une nouvelle version publiée sur GitHub et la télécharger au clic
- [x] Licence MIT
- [x] Renvoyer un message privé en cherchant un nouveau chemin
- [x] Version néerlandaise, à faire relire
- [x] Version anglaise
- [x] Sauvegarder et restaurer les données de l'application, contacts compris
- [x] Demander la mise à jour de la géolocalisation au lancement de l'app
- [x] Ajouter un contact avec son lien MeshCore ou sa clé
- [x] Fiche au clic sur un nom ou sur une étape d'un message
- [x] Derniers relais empruntés, sur la fiche complète
- [x] Choisir l'apparence : jour, nuit ou comme l'ordinateur
